//! Vehicle door locks, remote `DOOR_MOTOR` control, initial open/lock state
//! on generated vehicles, and `NEEDS_WINDOW`/`DOOR_MOTOR` mount rules
//! (`veh-door-fittings`, BN `vehicle.cpp:812-838,909-926,1839-1852,1928-1938`,
//! `vehicle_use.cpp:181-254`, `map.cpp:4834-4850`).

use anyhow::{ensure, Result};
use std::collections::BTreeSet;

use super::super::{
    systems::{Case, System},
    PartDefinition, Pool, Store, Vehicle, VehicleCatalog, VehicleWork, World,
};
use crate::{
    random::Random,
    world::{gates, YOUR_FOLLOWERS},
    Point,
};

/// Battery energy consumed per door/curtain toggled via a `DOOR_MOTOR`.
pub const DOOR_MOTOR_COST_J: u64 = 100;

/// Salt for the dedicated door-fitting dice stream during vehicle generation.
pub(in crate::world) const DOOR_STREAM: u64 = 0x7665_685f_646f_6f72;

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

/// Whether the vehicle prototype forbids automatically locking doors.
pub(super) fn prototype_forbids_locks(v: &Vehicle, data: &VehicleCatalog) -> bool {
    prototype_has(v, data, "VEHICLE_NO_LOCKS")
}

fn prototype_has(v: &Vehicle, data: &VehicleCatalog, flag: &str) -> bool {
    data.prototypes()
        .get(&v.prototype)
        .and_then(|proto| proto.extra.get::<Vec<String>>("flags").ok().flatten())
        .is_some_and(|flags| flags.iter().any(|f| f == flag))
}

impl World<'_> {
    /// Whether a new vehicle locks its doors after its condition `rolled` it.
    /// Without VEHICLE_LOCKS only some prototypes do.
    pub(in crate::world::vehicles) fn door_locks(
        &self,
        id: u32,
        rolled: bool,
        data: &VehicleCatalog,
    ) -> bool {
        if self.asked_bool("VEHICLE_LOCKS") != Some(false) {
            return rolled;
        }
        self.vehicle(id)
            .is_some_and(|v| prototype_has(v, data, "VEHICLE_LOCKED"))
    }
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
    /// BN `map.cpp:4840`: a locked door yields only to its owner while the
    /// vehicle itself is unlocked (has key / hotwired).
    pub(super) fn may_open_locked(&self, v: &Vehicle) -> bool {
        let v = self.lowest_deck(v.id).unwrap_or(v);
        v.is_player_owned() && !v.locked()
    }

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
            VehicleWork::Raise { .. } | VehicleWork::Repair(_) => None,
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

    /// Energy available to operate a `DOOR_MOTOR` on vehicle `id`.
    /// Uses the shared vehicle power network starting at
    /// `gates::VEH_DOOR_MOTOR_NETWORK_POWER`, or local `battery_j` before it.
    pub fn vehicle_door_motor_power_j(&self, id: u32) -> u64 {
        if self.in_wave(gates::VEH_DOOR_MOTOR_NETWORK_POWER) {
            self.vehicle_network_charge_j(id).unwrap_or(0)
        } else {
            self.vehicle(id).map_or(0, |v| v.battery_j)
        }
    }

    /// Deduct `joules` for one `DOOR_MOTOR` operation without partial drains.
    fn draw_door_motor_power(&mut self, id: u32, joules: u64) -> bool {
        if !self.in_wave(gates::VEH_DOOR_MOTOR_NETWORK_POWER) {
            let Some(v) = self.vehicle(id) else {
                return false;
            };
            if v.battery_j < joules {
                return false;
            }
            self.vehicle_mut(id).battery_j -= joules;
            return true;
        }
        let Some(fleet) = self.fleet.as_ref() else {
            return false;
        };
        let linked = self.linked_charge_j(&fleet.state, id).is_some();
        if !linked {
            if self.vehicle_network_charge_j(id).unwrap_or(0) < joules {
                return false;
            }
            let missing = self.draw_vehicle_power(id, joules);
            debug_assert_eq!(missing, 0);
            return true;
        }
        let order = self.resolve_links(&fleet.state).walk(Store::Vehicle(id));
        let mut banks = self.circuits(self.elapsed_moves);
        if self.walk_charge_j(&fleet.state, &banks, &order) < joules {
            return false;
        }
        let state = &mut self.fleet.as_mut().expect("enabled").state;
        let cables = state.cables.as_mut().expect("linked");
        let mut pool = Pool {
            vehicles: &mut state.vehicles,
            capacities: &[],
            banks: &mut banks,
            cables: &mut cables.grid,
        };
        let missing = pool.draw(&order, joules);
        debug_assert_eq!(missing, 0);
        self.commit_banks(&banks);
        self.reconcile_vehicle_power();
        true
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

        let mut report = MotorReport::default();
        let mut handled = BTreeSet::new();
        for (part, open) in targets {
            if handled.contains(&part)
                || self.vehicle(id).expect("checked").parts[part]
                    .systems
                    .is_open()
                    == open
            {
                continue;
            }
            let leaves = v.leaves(&data, part);
            if !open {
                let blocked_at = leaves
                    .iter()
                    .filter_map(|&leaf| v.position(v.parts[leaf].offset))
                    .find(|&p| {
                        p == self.player
                            || self.npc_at(p).is_some()
                            || self.zombies.iter().any(|z| z.position == p)
                    });
                if let Some(p) = blocked_at {
                    if matches!(action, MotorAction::Toggle(_)) {
                        return Err(MotorRefusal::Occupied(p));
                    }
                    report.blocked.push((part, p));
                    continue;
                }
            }
            if !self.draw_door_motor_power(id, DOOR_MOTOR_COST_J) {
                if report.changed.is_empty() {
                    return Err(MotorRefusal::NoPower);
                }
                break;
            }
            report.drained_j += DOOR_MOTOR_COST_J;
            let cur = self.vehicle_mut(id);
            for leaf in leaves {
                cur.parts[leaf].systems.set_open(open);
                if open {
                    cur.parts[leaf].systems.set_locked(false);
                }
                handled.insert(leaf);
            }
            report.changed.push(part);
        }
        if !report.changed.is_empty() {
            self.refresh_vehicle_sight();
            self.refresh_senses();
        }
        Ok(report)
    }

    /// The vehicle and its locked doors on the square `at`, for a lock pick.
    pub(in crate::world) fn locked_vehicle_doors(&self, at: Point) -> Option<(u32, Vec<usize>)> {
        if !self.door_fittings_enabled() {
            return None;
        }
        let v = self.vehicle_at(at)?;
        let data = self.fleet.as_ref()?.data.clone();
        let parts: Vec<usize> = v
            .stack(&data, v.mount_at(at)?)
            .into_iter()
            .filter_map(|(i, d)| {
                (d.flags.contains("OPENABLE") && v.parts[i].systems.is_locked()).then_some(i)
            })
            .collect();
        (!parts.is_empty()).then_some((v.id, parts))
    }

    /// Release the door locks on the square `at`.
    pub(in crate::world) fn unlock_vehicle_doors(&mut self, at: Point) {
        if let Some((id, parts)) = self.locked_vehicle_doors(at) {
            for i in parts {
                self.vehicle_mut(id).parts[i].systems.set_locked(false);
            }
        }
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

    /// What: a `DOOR_MOTOR` draws from a connected power grid (using bank kJ
    /// and cable `carry_j` remainder) and from another deck of a multi-deck
    /// vehicle, and refuses without partial drain when less than
    /// `DOOR_MOTOR_COST_J` remains. Why: #582 cut powered doors off from grid
    /// and upper-deck batteries. How: attach a `GridCable` to a grid battery
    /// bank and test an upper-deck battery via `VEH_DECKS`.
    #[test]
    fn door_motor_uses_grid_and_upper_deck_power() {
        use crate::{
            catalog::checkout,
            map::{
                conditions::{ActiveTile, Bank as SavedBank, Conditions, TileState},
                NativeFloor,
            },
            world::{
                settlement::Wiring,
                vehicles::{Banks, GridCable, VehicleAction::Board},
            },
            Cell, Map,
        };
        use std::{collections::BTreeSet, sync::Arc};

        let data = checkout::data();
        let cars = data.vehicle_catalog().unwrap();
        let connector = Point { x: 2, y: 2 };
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut cells = vec![floor; 24 * 24];
        cells[2 * 24 + 2].furniture = data.furniture("f_cable_connector");
        cells[2 * 24 + 3].furniture = data.furniture("f_battery_small");
        let mut map = Map::from_cells(data, 24, 24, cells);
        map.native = Some(Arc::new(NativeFloor {
            bare: Default::default(),
            origin: [0, 0, 0],
            saved: u128::MAX,
            connections: [0; 6],
            offsets: Default::default(),
            sky: Default::default(),
            sites: Default::default(),
        }));
        map.conditions = Some(Arc::new(Conditions {
            fields: vec![],
            batteries: vec![SavedBank {
                position: Point { x: 3, y: 2 },
                stored: 2,
                capacity: 500,
            }],
            devices: vec![ActiveTile {
                position: connector,
                last: 0,
                state: TileState::Connector {
                    vehicles: vec![[10, 10, 0]],
                },
            }],
        }));
        let mut w = World::new(map, Point { x: 20, y: 20 }).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_vehicles(cars, Calendar::default()).unwrap();
        w.enable_vehicle_assembly().unwrap();
        w.enable_vehicle_cables().unwrap();
        let id = w
            .spawn_vehicle("car", Point { x: 10, y: 10 }, Direction::East, 0)
            .unwrap();
        let door_offset = w
            .vehicle(id)
            .unwrap()
            .parts
            .iter()
            .find(|p| p.hp > 0 && cars.parts()[&p.part].flags.contains("OPENABLE"))
            .unwrap()
            .offset;
        {
            let v = w.vehicle_mut(id);
            v.battery_j = 0;
            let mut motor = v.parts[0].clone();
            motor.part = "door_motor".into();
            motor.offset = door_offset;
            motor.hp = 1;
            motor.fuel = None;
            motor.charges = 0;
            motor.systems = Default::default();
            v.parts.push(motor);
            v.sync_part_ids(cars);
            for p in &mut v.parts {
                p.systems.set_open(false);
                p.systems.set_locked(false);
            }
        }
        w.player = w
            .vehicle(id)
            .unwrap()
            .parts
            .iter()
            .find(|p| cars.parts()[&p.part].flags.contains("SEAT"))
            .and_then(|p| w.vehicle(id).unwrap().position(p.offset))
            .unwrap();
        w.import_grid_entries();
        let wiring = Wiring {
            nodes: BTreeSet::from([[0, 0, 0]]),
            links: vec![],
        };
        w.enable_native_networks(&wiring, BTreeSet::new()).unwrap();
        let spool = w
            .give_starting_item(data.item_kind("jumper_cable").unwrap())
            .unwrap();
        w.import_grid_cable(GridCable {
            vehicle: id,
            mount: [0, 0],
            target: [2, 2, 0],
            item: spool,
            cable: "jumper_cable".into(),
            rank: 0,
            carry_j: 0,
        })
        .unwrap();
        w.vehicle_action(id, Board).unwrap();

        let door_part = w.vehicle_motor_doors(id)[0].part;
        assert_eq!(w.vehicle_network_charge_j(id), Some(2_000));
        let rep = w
            .control_vehicle_doors(id, MotorAction::Toggle(door_part))
            .unwrap();
        assert_eq!(rep.drained_j, DOOR_MOTOR_COST_J);
        assert_eq!(w.vehicle(id).unwrap().battery_j, 0);
        assert_eq!(w.grid_at(connector).unwrap().available_kj(), 1);
        assert_eq!(w.grid_cables()[0].carry_j, 900);
        assert_eq!(w.vehicle_network_charge_j(id), Some(1_900));

        // Second toggle consumes from cable carry_j without touching the bank.
        w.control_vehicle_doors(id, MotorAction::Toggle(door_part))
            .unwrap();
        assert_eq!(w.grid_at(connector).unwrap().available_kj(), 1);
        assert_eq!(w.grid_cables()[0].carry_j, 800);

        // With 0 kJ in the bank and 50 J in carry_j, refuse without partial drain.
        let mut banks = w.circuits(w.elapsed_moves);
        banks.shift([0, 0, 0], 1, false);
        w.commit_banks(&banks);
        w.fleet
            .as_mut()
            .unwrap()
            .state
            .cables
            .as_mut()
            .unwrap()
            .grid[0]
            .carry_j = 50;
        assert_eq!(
            w.control_vehicle_doors(id, MotorAction::Toggle(door_part)),
            Err(MotorRefusal::NoPower)
        );
        assert_eq!(w.grid_cables()[0].carry_j, 50);

        // Multi-deck: empty lower deck draws from charged upper deck.
        let deck_map = serde_json::from_value::<MapSpec>(json!({
            "rows": vec![".".repeat(40); 40],
            "fill_ter": "t_pavement"
        }))
        .unwrap()
        .build(data)
        .unwrap();
        let mut deck_w = World::new(deck_map.clone(), Point { x: 0, y: 0 }).unwrap();
        deck_w.set_survivor(Survivor::new(data)).unwrap();
        deck_w.enable_wave(Wave::CURRENT).unwrap();
        deck_w.enable_settlement(Calendar::default()).unwrap();
        deck_w.enable_vehicles(cars, Calendar::default()).unwrap();
        deck_w.enable_vehicle_assembly().unwrap();
        deck_w.enable_vehicle_cables().unwrap();
        deck_w
            .enter_zone(
                &crate::overmap::RegionCoord::new(1, 0).zone_id(),
                Some(World::new(deck_map, Point { x: 0, y: 0 }).unwrap()),
            )
            .unwrap();
        let lower = deck_w
            .spawn_vehicle(
                "bus_double_decker",
                Point { x: 20, y: 20 },
                Direction::East,
                0,
            )
            .unwrap();
        let (d_off, seat_pos) = {
            let v = deck_w.vehicle(lower).unwrap();
            let off = v
                .parts
                .iter()
                .find(|p| p.hp > 0 && cars.parts()[&p.part].flags.contains("OPENABLE"))
                .unwrap()
                .offset;
            let seat = v
                .parts
                .iter()
                .find(|p| cars.parts()[&p.part].flags.contains("CONTROLS"))
                .and_then(|p| v.position(p.offset))
                .unwrap();
            (off, seat)
        };
        {
            let v = deck_w.vehicle_mut(lower);
            v.battery_j = 0;
            let mut motor = v.parts[0].clone();
            motor.part = "door_motor".into();
            motor.offset = d_off;
            motor.hp = 1;
            motor.fuel = None;
            motor.charges = 0;
            motor.systems = Default::default();
            v.parts.push(motor);
            v.sync_part_ids(cars);
            for p in &mut v.parts {
                p.systems.set_open(false);
                p.systems.set_locked(false);
            }
        }
        let upper = deck_w.decks(lower).nth(1).unwrap().id;
        deck_w.vehicle_mut(upper).battery_j = DOOR_MOTOR_COST_J * 2 + 50;
        deck_w.player = seat_pos;
        deck_w.vehicle_action(lower, Board).unwrap();
        let d_part = deck_w.vehicle_motor_doors(lower)[0].part;
        assert_eq!(
            deck_w.vehicle_network_charge_j(lower),
            Some(DOOR_MOTOR_COST_J * 2 + 50)
        );
        deck_w
            .control_vehicle_doors(lower, MotorAction::Toggle(d_part))
            .unwrap();
        assert_eq!(deck_w.vehicle(lower).unwrap().battery_j, 0);
        assert_eq!(
            deck_w.vehicle(upper).unwrap().battery_j,
            DOOR_MOTOR_COST_J + 50
        );
    }
}
