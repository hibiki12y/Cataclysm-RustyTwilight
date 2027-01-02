//! The same commands drive the map and vehicle console. Only successful
//! actions are recorded. Cargo and batteries retain their physical item ids.

mod autodrive;
mod controls_menu;
pub(crate) use controls_menu::CONTROLS;
mod device_list;
mod doors;
mod engines;
mod examine;
mod fittings;
mod flight;
pub(super) mod furniture;
mod generators;
pub(super) mod grab;
pub(super) mod handling;
mod inspection;
mod lamps;
pub(crate) use inspection::{VehiclePlan, INSPECTION, TEXT_CHARS};
mod noise;
mod pump;
mod security;

use super::theft::Held;
use anyhow::{bail, ensure, Context, Result};
use crt_core::ThiefMode;
use crt_core::{
    vehicles::{Cooling, CoolingUnit, Start, Vehicle, VehicleAction, VehicleReport, VehicleWork},
    Direction, Disturbed, ItemInstance, World,
};
use serde::{Deserialize, Serialize};

use super::{
    panels::{Deed, Step},
    Mode, PanelDef, PanelMenu, Session,
};
use crate::{
    messages::Message,
    mission::{Mission, Phase},
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

/// Everything on a vehicle that the player can switch or set, besides the
/// older keys of the console. A system of the core that has a control brings
/// one [`Device`] in its own module and one line in `device_list.rs`.
#[cfg(not(test))]
use device_list::DEVICES;
/// The same, and then the entries that only tests have.
#[cfg(test)]
const DEVICES: &[&Device] = &crate::controls::joined::<_, { device_list::DEVICES.len() + 2 }>(
    device_list::DEVICES,
    &[&tests::LAMP, &tests::WHEEL],
);

/// One kind of row in the list of devices.
#[cfg_attr(not(test), allow(dead_code))] // Until the first device.
pub(crate) struct Device {
    /// The history names it, so it can never change or go to another device.
    /// Counts from 1.
    pub number: u8,
    /// Whether it also works while the vehicle moves.
    pub moving: bool,
    /// The parts of this vehicle that have it, or `None` once for a device of
    /// the whole vehicle. The rules of a wave belong here.
    pub mounts: fn(&Mission, &Vehicle) -> Vec<Option<usize>>,
    pub row: fn(&Mission, &Vehicle, Option<usize>, Language) -> DeviceRow,
    /// By the rules of [`PanelDef`]'s `choose`: check everything, and return
    /// `Changed` only after a change. `Deed::Act('.')` switches it. Another
    /// step can ask for a text or a square, which comes back as the next deed.
    /// The list itself reports the new state of the row.
    pub act: fn(&mut Mission, vehicle: u32, part: Option<usize>, &Deed) -> Result<Step>,
}

pub(crate) struct DeviceRow {
    pub name: String,
    pub state: String,
    pub detail: String,
    /// False for example while its part is broken.
    pub enabled: bool,
}

/// What can be switched on this vehicle, in a fixed order.
pub(crate) fn devices<'a>(
    game: &'a Mission,
    v: &'a Vehicle,
) -> impl Iterator<Item = (&'static Device, Option<usize>)> + 'a {
    device_rows(game, v, false)
}

/// Filter before collecting mounts so the mend screen never offers controls
/// or devices on the same vehicle, even if they share the engine's position.
fn device_rows<'a>(
    game: &'a Mission,
    v: &'a Vehicle,
    mending: bool,
) -> impl Iterator<Item = (&'static Device, Option<usize>)> + 'a {
    DEVICES
        .iter()
        .filter(move |device| !mending || fittings::is_fault(device.number))
        .flat_map(move |&device| {
            let mounts = (device.mounts)(game, v);
            mounts.into_iter().map(move |part| (device, part))
        })
}

/// A row id from the vehicle, the device and the part. None of them changes
/// while the row is there, however many other rows come and go.
fn device_id(v: &Vehicle, device: &Device, part: Option<usize>) -> u64 {
    let part = part.map_or(0, |part| part as u64 + 1);
    u64::from(v.id) << 32 | u64::from(device.number) << 24 | part
}

pub(crate) const DEVICE_LIST: PanelDef = PanelDef {
    id: "vehicle-devices",
    key: None,
    label: ("장치", "Devices"),
    available: |session| {
        let game = &session.mission;
        !game.phase.finished()
            && game.campaign.is_some()
            && session.panel.device_vehicles(session).into_iter().any(|v| {
                device_rows(game, v, session.panel.vehicle_mending)
                    .next()
                    .is_some()
            })
    },
    open: |_| Step::Free,
    content: device_list,
    choose: use_device,
};

fn device_list(session: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let game = &session.mission;
    let mut list = ListPanel::new(DEVICE_LIST.id, lang.text("차량 장치", "Vehicle devices"));
    for v in menu.device_vehicles(session) {
        if !menu.pages.is_empty() {
            let title = if menu.vehicle_mending {
                lang.text("고장 수리", "Mend vehicle faults")
            } else {
                lang.text("전자기기 제어", "Electronics controls")
            };
            list.title = format!("{title} · {}", lang.vehicle_name(&game.world, v));
        }
        for (device, part) in device_rows(game, v, menu.vehicle_mending) {
            let row = (device.row)(game, v, part, lang);
            let place = part.map_or(format!("#{}", v.id), |part| {
                format!("#{}-{}", v.id, part + 1)
            });
            let id = device_id(v, device, part);
            list.rows.push(PanelRow {
                detail: row.detail,
                enabled: row.enabled && (device.moving || v.speed == 0),
                ..PanelRow::new(id, [place, row.name, row.state])
            });
        }
    }
    list.action(
        '.',
        if menu.vehicle_mending {
            lang.text("보수", "Mend")
        } else {
            lang.text("전환", "Switch")
        },
    );
    list
}

fn use_device(session: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let game = &session.mission;
    if session.panel.vehicle_mending {
        ensure!(
            crate::view::panels::selected(session) == Some(row),
            "the selected fault has changed"
        );
    }
    let found = session
        .panel
        .device_vehicles(session)
        .into_iter()
        .find_map(|v| {
            device_rows(game, v, session.panel.vehicle_mending)
                .find(|&(device, part)| device_id(v, device, part) == row)
                .map(|(device, part)| (v, device, part))
        });
    let (v, device, part) = found.context("no such device in reach")?;
    ensure!(device.moving || v.speed == 0, "brake first");
    let describe = |game: &Mission, v: &Vehicle| {
        [Language::Ko, Language::En].map(|lang| (device.row)(game, v, part, lang))
    };
    let before = describe(game, v);
    ensure!(before[0].enabled, "this device does not work now");
    let claimed = game.world.vehicle_theft_question(v.id).is_some();
    ensure!(
        !claimed || game.world.thief_mode() == ThiefMode::Always,
        "this is not your vehicle"
    );
    let id = v.id;
    let was = before[0].state.clone();
    let game = &mut session.mission;
    let step = (device.act)(game, id, part, deed)?;
    if step == Step::Changed {
        game.world.meddle_with_vehicle(id);
        // The change can also destroy the part or the vehicle.
        let after = game
            .world
            .vehicle(id)
            .filter(|v| part.is_none() || (device.mounts)(game, v).contains(&part))
            .map_or(before, |v| describe(game, v));
        let missed = fittings::missed(device.number, deed, after[0].state == was)
            .or_else(|| fittings::paused_mend(game, device.number));
        let [ko, en] = after.map(|row| format!("{}: {}", row.name, row.state));
        session.tell(missed.unwrap_or_else(|| Message::new(Tone::Good, &ko, &en)));
    }
    Ok(step)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VehicleInput {
    #[default]
    Drive,
    Coolers,
    Store,
    Take,
    Refuel,
    Tanks,
    Charge,
    Discharge,
    Cables,
    Repair,
    Remove,
    Install,
    Build,
    Extend,
    Fold,
    Unfold,
}

impl VehicleInput {
    fn key(self) -> char {
        use VehicleInput::*;
        match self {
            Drive => 'g',
            Coolers => 'j',
            Store => 'o',
            Take => 't',
            Refuel => 'f',
            Tanks => '-',
            Charge => 'c',
            Discharge => 'u',
            Cables => '=',
            Repair => 'm',
            Remove => 'x',
            Install => 'i',
            Build => 'n',
            Extend => 'h',
            Fold => 'z',
            Unfold => 'v',
        }
    }

    pub fn work(self) -> bool {
        matches!(
            self,
            Self::Repair | Self::Remove | Self::Install | Self::Extend
        )
    }
    pub fn assembly(self) -> bool {
        matches!(self, Self::Build | Self::Extend | Self::Fold | Self::Unfold)
    }
    pub fn targeted(self) -> bool {
        matches!(self, Self::Build | Self::Extend | Self::Unfold)
    }
    pub fn independent(self) -> bool {
        matches!(self, Self::Build | Self::Unfold)
    }
    pub fn transfer(self) -> bool {
        self.liquid_transfer() || matches!(self, Self::Charge | Self::Discharge)
    }
    fn liquid_transfer(self) -> bool {
        matches!(self, Self::Refuel | Self::Tanks)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CableFeedback {
    pub other: u32,
    pub item: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TankFeedback {
    /// Zero-based index in the original vehicle part order.
    pub part: usize,
    pub item: u64,
    pub drain: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleFeedback {
    pub id: u32,
    pub input: VehicleInput,
    pub moves: u64,
    pub moved: u8,
    pub collision: bool,
    pub transferred: u32,
    pub produced: usize,
    /// Zero-based mount of the individual appliance switched this turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooler: Option<usize>,
    /// The far vehicle and the physical cable used by the last action.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cable: Option<CableFeedback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tank: Option<TankFeedback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignition: Option<crt_core::vehicles::Start>,
    /// Work on a part is not done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
}

impl VehicleFeedback {
    fn of(id: u32, input: VehicleInput, report: &VehicleReport) -> Self {
        Self {
            id,
            input,
            moves: report.elapsed,
            moved: report.moved,
            collision: report.collision,
            transferred: report.transferred,
            produced: report.produced.len(),
            cooler: None,
            cable: None,
            tank: None,
            ignition: report.ignition.map(|ignition| ignition.result),
            interrupted: report.interrupted,
        }
    }

    pub(crate) fn valid_tank(self, world: &World, v: &Vehicle) -> bool {
        let Some(tank) = self.tank else {
            return self.input != VehicleInput::Tanks;
        };
        if self.input != VehicleInput::Tanks
            || !world.tank_liquids_enabled()
            || !(1..=u32::from(u16::MAX)).contains(&self.transferred)
            || !VehicleMenu::tanks(world, v).contains(&tank.part)
        {
            return false;
        }
        let part = &v.parts[tank.part];
        let stack = world.contents(tank.item);
        if tank.drain {
            return stack.is_some_and(|s| {
                u32::from(s.charges) >= self.transferred
                    && (part.charges == 0 || part.fuel.as_deref() == Some(world.item_id(s.kind)))
            });
        }
        // A factory seal may have opened during the pour. The same
        // physical vessel must still fit the reported original contents.
        let Some(slot) = world
            .instance(tank.item)
            .and_then(|i| world.item_definition(i.kind))
            .and_then(|d| d.container)
            .filter(|slot| slot.watertight)
        else {
            return false;
        };
        let Some(liquid) = part
            .fuel
            .as_deref()
            .and_then(|name| world.map().catalog().item_definition(name))
        else {
            return false;
        };
        part.charges >= self.transferred
            && !stack.is_some_and(|s| world.item_id(s.kind) != liquid.id)
            && (self.transferred as u16)
                .checked_add(stack.map_or(0, |s| s.charges))
                .is_some_and(|n| liquid.volume_for(n) <= slot.capacity_ml)
    }

    pub(crate) fn valid_cable(self, world: &World) -> bool {
        let Some(cable) = self.cable else {
            return self.input != VehicleInput::Cables;
        };
        // A grid cable names its own vehicle and can only be taken off.
        if self.id == cable.other {
            return self.input == VehicleInput::Cables
                && world.imported_grid_cables() > 0
                && self.produced == 1
                && world.is_vehicle_cable(cable.item)
                && world.grid_cables().iter().all(|c| c.item != cable.item)
                && world
                    .instance(cable.item)
                    .is_some_and(|item| item.position.is_none());
        }
        if self.input != VehicleInput::Cables
            || !world.vehicle_cables_enabled()
            || !world
                .vehicle(cable.other)
                .is_some_and(|v| v.zone == world.active_zone() && v.folded_item.is_none())
        {
            return false;
        }
        // A tow line is judged by its own cable: a power cable may still join
        // the same two vehicles.
        if world.is_tow_cable(cable.item) {
            return match world.vehicle_tows().iter().find(|t| t.item == cable.item) {
                Some(t) => self.produced == 0 && t.involves(self.id) && t.involves(cable.other),
                // Damage can take a tow line away at any later time.
                None => {
                    self.produced == 0 || self.produced == 1 && world.instance(cable.item).is_some()
                }
            };
        }
        let link = world.vehicle_cables().iter().find(|link| {
            (link.a == self.id && link.b == cable.other)
                || (link.b == self.id && link.a == cable.other)
        });
        match self.produced {
            0 => link.is_some_and(|link| link.item == cable.item),
            1 => {
                link.is_none()
                    && world.is_vehicle_cable(cable.item)
                    && world
                        .instance(cable.item)
                        .is_some_and(|item| item.position.is_none())
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VehicleMenu {
    pub vehicle: usize,
    pub input: VehicleInput,
    pub index: usize,
    pub amount: Option<u32>,
    /// Row in cargo_holds(). None automatically chooses the first fit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<usize>,
    pub part: String,
    pub editing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<char>,
    typing: bool,
    #[serde(skip)]
    pub blocked: bool,
    /// The key of the last refusal, for the words of its reason.
    #[serde(skip)]
    pub refused: Option<char>,
}

impl VehicleMenu {
    pub fn nearby<'a>(world: &'a World) -> Vec<&'a Vehicle> {
        if let Some(v) = world.boarded_vehicle() {
            return vec![v];
        }
        let here = world.player();
        let remote = world
            .cruise_enabled()
            .then(|| world.remote_vehicle())
            .flatten();
        world
            .vehicles()
            .filter(|v| {
                v.zone == world.active_zone()
                    && (remote == Some(v.id)
                        || v.parts
                            .iter()
                            .filter_map(|part| v.position(part.offset))
                            .any(|p| {
                                p.x.abs_diff(here.x) <= 1
                                    && p.y.abs_diff(here.y) <= 1
                                    && (!world.senses_enabled() || world.can_see(p))
                            }))
            })
            .collect()
    }

    /// What the console lists: the vehicles in reach, and then the decks right
    /// above and below them, on which one can only work.
    pub fn listed<'a>(world: &'a World) -> Vec<&'a Vehicle> {
        let mut found = Self::nearby(world);
        if world
            .boarded_vehicle()
            .is_some_and(|on| !on.is_upper_deck())
        {
            return found;
        }
        let decks: Vec<_> = found
            .iter()
            .filter(|v| v.has_decks())
            .flat_map(|v| {
                let beside = v.level();
                world
                    .decks(v.id)
                    .filter(move |deck| deck.level().abs_diff(beside) == 1)
            })
            .collect();
        found.extend(decks);
        found
    }

    /// Nobody can step off an upper deck to stand beside the vehicle.
    fn hands_free(world: &World) -> bool {
        world.boarded_vehicle().map_or(true, Vehicle::is_upper_deck)
    }

    /// Whether the new frame goes on top of the chosen part.
    pub fn upward(&self) -> bool {
        self.direction == Some('^')
    }

    pub fn coolers<'a>(world: &'a World, id: u32) -> impl Iterator<Item = CoolingUnit<'a>> {
        world.vehicle_coolers(id).into_iter()
    }

    /// Include empty and broken tanks even when no vessel is available.
    pub(crate) fn tanks(world: &World, v: &Vehicle) -> Vec<usize> {
        let Ok(data) = world.map().catalog().vehicle_catalog() else {
            return Vec::new();
        };
        v.parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                data.parts()
                    .get(&p.part)?
                    .flags
                    .contains("FLUIDTANK")
                    .then_some(i)
            })
            .collect()
    }

    pub fn items(&self, world: &World, v: &Vehicle) -> Vec<ItemInstance> {
        use VehicleInput::*;
        if self.input == Take {
            return v
                .cargo
                .iter()
                .filter_map(|&id| world.cargo_item(id))
                .collect();
        }
        world
            .instances()
            .filter(|it| match self.input {
                Store => !it.equipped && it.position.map_or(true, |p| world.can_access_items(p)),
                Refuel => {
                    (world.contents(it.id).is_some()
                        && it.position.map_or(true, |p| world.can_access_items(p)))
                        || world.solid_fuel_item(v.id, it.id)
                }
                Charge | Discharge => {
                    it.position.is_none()
                        && world.battery(it.id).is_some_and(|cell| {
                            if self.input == Charge {
                                cell.rechargeable && cell.charges < cell.capacity
                            } else {
                                cell.charges > 0
                            }
                        })
                }
                _ => false,
            })
            .collect()
    }

    pub fn heading(&self) -> Direction {
        match self.direction {
            Some('w') => Direction::North,
            Some('s') => Direction::South,
            Some('a') => Direction::West,
            _ => Direction::East,
        }
    }
    pub fn len(&self, world: &World, v: Option<&Vehicle>) -> usize {
        if self.input == VehicleInput::Build {
            return world.initial_frames().len();
        }
        if self.input == VehicleInput::Unfold {
            return world.folded_vehicles().count() + world.unfoldable_items().len();
        }
        let Some(v) = v else {
            return 0;
        };
        if self.input.work() {
            v.parts.len()
        } else if self.input == VehicleInput::Tanks {
            world.vehicle_tank_options(v.id).len()
        } else if self.input == VehicleInput::Cables {
            world.vehicle_cable_options(v.id).len()
        } else if self.input == VehicleInput::Coolers {
            Self::coolers(world, v.id).count()
        } else if self.input == VehicleInput::Drive {
            0
        } else {
            self.items(world, v).len()
        }
    }

    pub fn valid(&self, game: &Mission, mode: Mode) -> bool {
        if mode != Mode::Vehicle {
            return *self == Self::default();
        }
        let world = &game.world;
        if game.phase.finished() || !world.vehicles_enabled() || game.campaign.is_none() {
            return false;
        }
        let vehicles = Self::listed(world);
        let v = vehicles.get(self.vehicle).copied();
        if self.input.assembly() && (!world.vehicle_assembly_enabled() || !Self::hands_free(world))
        {
            return false;
        }
        if self.input.independent() {
            if self.vehicle != 0 {
                return false;
            }
        } else if v.is_none() {
            return vehicles.is_empty() && *self == Self::default();
        }
        if self.input == VehicleInput::Tanks && !world.tank_liquids_enabled() {
            return false;
        }
        if self.input == VehicleInput::Cables && !world.vehicle_cables_enabled() {
            return false;
        }
        let count = self.len(world, v);
        if self.input == VehicleInput::Coolers
            && (!world.compartment_cooling_enabled() || count == 0)
        {
            return false;
        }
        if let Some(row) = self.hold {
            if self.input != VehicleInput::Store
                || !v.is_some_and(|v| row < world.cargo_holds(v.id).len())
            {
                return false;
            }
        }
        self.index < count.max(1)
            && (!self.typing || (count > 0 && self.amount.is_none() && !self.editing))
            && (self.amount.is_none() || (count > 0 && self.input.transfer()))
            && (!self.input.liquid_transfer()
                || self.amount.unwrap_or_default() <= u32::from(u16::MAX))
            && (matches!(self.input, VehicleInput::Install | VehicleInput::Extend)
                || (self.part.is_empty() && !self.editing))
            && self.direction.map_or(true, |d| match d {
                '^' => self.input == VehicleInput::Extend && world.vehicle_decks_enabled(),
                d => self.input.targeted() && "wasd".contains(d),
            })
            && self.part.len() <= 80
            && self.part.chars().all(part_char)
    }

    fn select(&mut self, input: VehicleInput) {
        *self = Self {
            vehicle: if input.independent() { 0 } else { self.vehicle },
            input,
            ..Default::default()
        };
    }

    fn number(&mut self, key: char, len: usize) -> Result<()> {
        let d = key as u32 - '0' as u32;
        if let Some(amount) = self.amount {
            let n = amount
                .checked_mul(10)
                .and_then(|a| a.checked_add(d))
                .context("transfer amount too large")?;
            ensure!(
                n > 0 && (!self.input.liquid_transfer() || n <= u32::from(u16::MAX)),
                "invalid transfer amount"
            );
            self.amount = Some(n);
        } else {
            let n = if self.typing {
                (self.index + 1) * 10
            } else {
                0
            } + d as usize;
            ensure!((1..=len).contains(&n), "invalid row");
            self.index = n - 1;
            self.typing = true;
        }
        Ok(())
    }

    fn command(&self, key: char) -> String {
        let mut command = format!("${}", "]".repeat(self.vehicle));
        if self.input != VehicleInput::Drive {
            command.push(self.input.key());
            if self.input != VehicleInput::Fold {
                command.push_str(&(self.index + 1).to_string());
            }
            if let Some(hold) = self.hold {
                command.push_str(&">".repeat(hold + 1));
            }
            if let Some(dir) = self.direction {
                command.push(dir);
            }
            if self.input == VehicleInput::Install
                || (self.input == VehicleInput::Extend && !self.part.is_empty())
            {
                command.push_str(&format!("/{}.", self.part));
            }
            if let Some(amount) = self.amount {
                command.push_str(&format!("*{amount}"));
            }
        }
        command.push(key);
        command
    }
}

/// Return the actions after a complete canonical installation. Input begins
/// immediately after the vehicle key and can contain literal command letters.
pub(crate) fn install_suffix(command: &str) -> Option<&str> {
    let work = command.trim_start_matches(']');
    let (row, input) = work.strip_prefix(['i', 'h'])?.split_once('/')?;
    let row = if work.starts_with('h') {
        row.strip_suffix(['w', 'a', 's', 'd', '^']).unwrap_or(row)
    } else {
        row
    };
    let (id, tail) = input.split_once("..")?;
    (!row.is_empty()
        && row.bytes().all(|b| b.is_ascii_digit())
        && !id.is_empty()
        && id.len() <= 80
        && id.chars().all(part_char))
    .then_some(tail)
}

fn part_char(ch: char) -> bool {
    ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '_' | '-')
}

impl Mission<'_> {
    pub fn vehicle_report(&self) -> Option<&VehicleFeedback> {
        self.campaign.as_ref()?.vehicle_report.as_ref()
    }

    fn note_vehicle(&mut self, report: VehicleFeedback) {
        self.campaign.as_mut().expect("campaign").vehicle_report = Some(report);
    }

    /// Go on with work on a part. True unless something disturbs it again.
    pub(in crate::controls) fn vehicle_work_on(&mut self, rest: &Disturbed) -> Result<bool> {
        let Disturbed::Vehicle(job) = rest else {
            bail!("no work on a vehicle");
        };
        let id = job.vehicle();
        let before = self.vehicle_report().filter(|report| report.id == id);
        let input = before
            .map(|report| report.input)
            .filter(|input| input.work());
        let input = input.unwrap_or(match job.work() {
            VehicleWork::Install { .. } => VehicleInput::Install,
            VehicleWork::Raise { .. } => VehicleInput::Extend,
            VehicleWork::Remove(_) => VehicleInput::Remove,
            VehicleWork::Repair(_) => VehicleInput::Repair,
        });
        let mut next = self.world.clone();
        let report = next.vehicle_work_on(
            rest,
            self.recipes().context("missing recipes")?,
            &self.training().context("missing skills")?.skills,
        )?;
        self.world = next;
        self.drop_reports();
        self.note_vehicle(VehicleFeedback {
            moves: self.world.elapsed_moves() - job.span().began(),
            ..VehicleFeedback::of(id, input, &report)
        });
        Ok(!report.interrupted)
    }

    /// Go on with the starter. True unless something disturbs it again.
    pub(in crate::controls) fn start_on(&mut self, rest: &Disturbed) -> Result<bool> {
        let &Disturbed::Engine { vehicle, span } = rest else {
            bail!("not a starter");
        };
        let report = self.world.start_on(rest)?;
        self.drop_reports();
        self.note_vehicle(VehicleFeedback {
            moves: self.world.elapsed_moves() - span.began(),
            ..VehicleFeedback::of(vehicle, VehicleInput::Drive, &report)
        });
        let result = report.ignition.map(|ignition| ignition.result);
        Ok(result != Some(Start::Interrupted))
    }

    fn use_vehicle(&mut self, menu: &VehicleMenu, key: char) -> Result<()> {
        use VehicleInput::*;
        let mut cooler = None;
        let mut cable = None;
        let mut tank = None;
        let (id, report) = if menu.input.independent() {
            let at = self
                .world
                .player()
                .neighbor(menu.heading())
                .context("outside map")?;
            if menu.input == Build {
                let frame = self
                    .world
                    .initial_frames()
                    .get(menu.index)
                    .context("no frame available")?
                    .0
                    .to_owned();
                let skills = self.training().context("missing skills")?.skills.clone();
                let recipes = self.recipes().context("missing recipes")?;
                self.world.build_vehicle(at, &frame, recipes, &skills)?
            } else {
                let folded_count = self.world.folded_vehicles().count();
                if menu.index < folded_count {
                    let id = self
                        .world
                        .folded_vehicles()
                        .nth(menu.index)
                        .context("no folded vehicle available")?
                        .0
                        .id;
                    (id, self.world.unfold_vehicle(id, at)?)
                } else {
                    let item = self
                        .world
                        .unfoldable_items()
                        .get(menu.index - folded_count)
                        .context("no folded vehicle available")?
                        .id;
                    self.world.unfold_item(item, at)?
                }
            }
        } else {
            let v = *VehicleMenu::listed(&self.world)
                .get(menu.vehicle)
                .context("no vehicle nearby")?;
            let id = v.id;
            ensure!(
                menu.input.work() || v.zone == self.world.active_zone(),
                "that deck is out of reach"
            );
            let mut worked = id;
            let report = if menu.input == Fold {
                self.world.fold_vehicle(id)?
            } else if menu.input == Tanks {
                let option = self
                    .world
                    .vehicle_tank_options(id)
                    .into_iter()
                    .nth(menu.index)
                    .context("no compatible tank and vessel")?;
                let amount = menu
                    .amount
                    .map(u16::try_from)
                    .transpose()?
                    .unwrap_or(option.available);
                ensure!(amount > 0, "enter an amount");
                tank = Some(TankFeedback {
                    part: option.part,
                    item: option.item,
                    drain: option.drain,
                });
                self.world.vehicle_tank_action(id, option, amount)?
            } else if menu.input == Cables {
                let option = self
                    .world
                    .vehicle_cable_options(id)
                    .into_iter()
                    .nth(menu.index)
                    .context("no vehicle cable action available")?;
                cable = Some(CableFeedback {
                    other: option.other,
                    item: option.item,
                });
                self.world.vehicle_cable_action(id, option)?
            } else if menu.input.work() {
                let work = match menu.input {
                    Repair => VehicleWork::Repair(menu.index),
                    Remove => VehicleWork::Remove(menu.index),
                    Extend => {
                        let anchor = v.parts.get(menu.index).context("invalid anchor")?;
                        let part = if menu.part.is_empty() {
                            &anchor.part
                        } else {
                            &menu.part
                        };
                        let [x, y] = anchor.offset;
                        let above = self.world.decks(id).find(|d| d.level() == v.level() + 1);
                        let (dx, dy) = match menu.heading() {
                            _ if menu.upward() => (0, 0),
                            Direction::North => (0, -1),
                            Direction::West => (-1, 0),
                            Direction::South => (0, 1),
                            _ => (1, 0),
                        };
                        let offset = [
                            x.checked_add(dx).context("invalid mount")?,
                            y.checked_add(dy).context("invalid mount")?,
                        ];
                        let part = part.clone();
                        let deck = if menu.upward() { above } else { Some(v) };
                        ensure!(
                            !deck.is_some_and(|v| v.parts.iter().any(|p| p.offset == offset)),
                            "choose an empty mount"
                        );
                        match deck {
                            Some(deck) => {
                                worked = deck.id;
                                VehicleWork::Install { part, offset }
                            }
                            None => VehicleWork::Raise { part, offset },
                        }
                    }
                    _ => {
                        ensure!(!menu.part.is_empty(), "enter a vehicle part id");
                        VehicleWork::Install {
                            part: menu.part.clone(),
                            offset: v.parts.get(menu.index).context("invalid mount")?.offset,
                        }
                    }
                };
                let mut next = self.world.clone();
                let result = next.start_vehicle_work(
                    worked,
                    work,
                    self.recipes().context("missing recipes")?,
                    &self.training().context("missing skills")?.skills,
                )?;
                self.world = next;
                result
            } else {
                let action = if menu.input == Drive {
                    use VehicleAction::*;
                    match key {
                        '0' => Release,
                        'b' => {
                            if self.world.boarded_vehicle().is_some()
                                && !(self.world.rider() && self.world.can_take_wheel())
                            {
                                Exit
                            } else {
                                Board
                            }
                        }
                        'e' => {
                            if self.world.lead_deck(v).engine_on {
                                Stop
                            } else {
                                Start
                            }
                        }
                        'l' => ToggleLights,
                        'y' => ToggleCooling(Cooling::Fridge),
                        'k' => ToggleCooling(Cooling::Freezer),
                        '5' => Brake,
                        // The keys of BN for the floor above and below.
                        '<' | '>' => Climb { up: key == '<' },
                        'w' | 's' | 'a' | 'd' | '7' | '9' | '1' | '3' | '.' => {
                            let (steer, throttle) = match key {
                                '7' => (-1, 1),
                                '9' => (1, 1),
                                '1' => (-1, -1),
                                '3' => (1, -1),
                                _ => (
                                    i8::from(key == 'd') - i8::from(key == 'a'),
                                    i8::from(key == 'w') - i8::from(key == 's'),
                                ),
                            };
                            DriverInput { steer, throttle }
                        }
                        _ => bail!("unknown driving action"),
                    }
                } else if menu.input == Coolers {
                    let part = VehicleMenu::coolers(&self.world, id)
                        .nth(menu.index)
                        .context("unknown cooling unit")?
                        .part;
                    cooler = Some(part);
                    VehicleAction::ToggleCoolingAt(part)
                } else {
                    let item = menu
                        .items(&self.world, v)
                        .get(menu.index)
                        .context("no eligible item")?
                        .id;
                    ensure!(menu.amount != Some(0), "enter an amount");
                    let amount = menu.amount.unwrap_or(u32::MAX);
                    match menu.input {
                        Store => match menu.hold {
                            None => VehicleAction::Store(item),
                            Some(row) => VehicleAction::StoreAt {
                                item,
                                part: self
                                    .world
                                    .cargo_holds(id)
                                    .get(row)
                                    .context("unknown compartment")?
                                    .part,
                            },
                        },
                        Take => VehicleAction::Retrieve(item),
                        Refuel => VehicleAction::Refuel {
                            item,
                            amount: amount.min(u32::from(u16::MAX)) as u16,
                        },
                        Charge => VehicleAction::Charge { item, amount },
                        Discharge => VehicleAction::Discharge { item, amount },
                        _ => unreachable!(),
                    }
                };
                match action {
                    VehicleAction::DriverInput { .. }
                    | VehicleAction::Brake
                    | VehicleAction::Climb { .. } => self.drive(action)?,
                    VehicleAction::Start => self.world.start_engine(id)?,
                    _ => self.world.vehicle_action(id, action)?,
                }
            };
            (id, report)
        };
        self.drop_reports();
        self.last = None;
        if report.elapsed == 0 {
            // Letting go and taking over take no time, and a checkpoint has
            // no report without one.
            return Ok(());
        }
        self.note_vehicle(VehicleFeedback {
            cooler,
            cable,
            tank,
            ..VehicleFeedback::of(id, menu.input, &report)
        });
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        Ok(())
    }
}

impl Session<'_> {
    /// A transfer tab can be opened for inspection even without a usable
    /// item. Keep its shortcuts in sync with the current vehicle's rows.
    pub(crate) fn empty_vehicle_transfer(&self) -> bool {
        let menu = &self.vehicle;
        if self.mode != Mode::Vehicle
            || !(menu.input.transfer() || menu.input == VehicleInput::Cables)
        {
            return false;
        }
        let world = &self.mission.world;
        let nearby = VehicleMenu::listed(world);
        menu.len(world, nearby.get(menu.vehicle).copied()) == 0
    }

    pub(crate) fn vehicle_info(&self) -> serde_json::Value {
        use serde_json::json;
        let world = &self.mission.world;
        let menu = &self.vehicle;
        let nearby = VehicleMenu::listed(world);
        let mut info = json!(menu);
        info["nearby"] = json!(nearby.iter().map(|v| v.id).collect::<Vec<_>>());
        if menu.input.independent() {
            info["rows"] = json!(menu.len(world, None));
            info["target"] = json!(world.player().neighbor(menu.heading()));
            if menu.input == VehicleInput::Build {
                info["frames"] = json!(world.initial_frames());
            } else {
                let mut folded: Vec<_> = world
                    .folded_vehicles()
                    .map(|(v, it)| {
                        json!({"vehicle": v.id, "item": it.id, "dimensions": world.dimensions(it)})
                    })
                    .collect();
                folded.extend(
                    world
                        .unfoldable_items()
                        .into_iter()
                        .map(|it| json!({"item": it.id, "dimensions": world.dimensions(it)})),
                );
                info["folded"] = json!(folded);
            }
        } else if let Some(v) = nearby.get(menu.vehicle) {
            info["selected"] = json!(v.id);
            info["capacity"] = json!(world.vehicle_capacity(v.id));
            info["storage"] = json!(world.vehicle_storage(v.id));
            if world.vehicle_cables_enabled() {
                info["network_charge_j"] = json!(world.vehicle_network_charge_j(v.id));
            }
            if world.vehicle_refrigeration_enabled() {
                info["holds"] = json!(world.cargo_holds(v.id));
            }
            if menu.input == VehicleInput::Tanks {
                let options = world.vehicle_tank_options(v.id);
                info["rows"] = json!(options.len());
                info["tank_options"] = json!(options);
                info["tanks"] =
                    json!(VehicleMenu::tanks(world, v).into_iter().map(|i|{
                    let part=&v.parts[i];
                    json!({"part":i, "name":part.part, "fuel":part.fuel, "charges":part.charges,
                        "liquid":part.liquid, "temperature":world.tank_temperature(v.id,i)})
                }).collect::<Vec<_>>());
                return info;
            }
            if menu.input == VehicleInput::Cables {
                let options = world.vehicle_cable_options(v.id);
                info["rows"] = json!(options.len());
                info["cable_options"] = json!(options);
                return info;
            }
            info["rows"] = json!(menu.len(world, Some(v)));
            if menu.input.work() {
                info["mount"] = json!(v.parts.get(menu.index));
            } else if menu.input == VehicleInput::Coolers {
                let units = world.vehicle_coolers(v.id);
                info["cooler"] = json!(units.get(menu.index).map(|h| h.part));
                if world.tank_liquids_enabled() {
                    info["coolers"] = json!(units);
                }
            } else if menu.input != VehicleInput::Drive {
                info["items"] = json!(menu
                    .items(world, v)
                    .iter()
                    .map(|i| json!({
                        "instance":i.id,"id":world.item_id(i.kind),"count":i.count,
                    }))
                    .collect::<Vec<_>>());
            }
        }
        info
    }

    pub(super) fn begin_vehicle(&mut self) -> Result<()> {
        ensure!(
            self.mission.campaign.is_some()
                && self.mission.world.vehicles_enabled()
                && !self.mission.phase.finished(),
            "vehicles unavailable"
        );
        self.cancel();
        self.mode = Mode::Vehicle;
        Ok(())
    }

    pub(super) fn vehicle_key(&mut self, key: char) -> Result<()> {
        use VehicleInput::*;
        let menu = &mut self.vehicle;
        menu.blocked = false;
        menu.refused = None;
        if menu.editing {
            match key {
                '.' | '/' | '\u{1b}' => menu.editing = false,
                '\u{8}' => {
                    menu.part.pop();
                }
                ch if part_char(ch) && menu.part.len() < 80 => menu.part.push(ch),
                _ => bail!("invalid part id"),
            }
            return Ok(());
        }
        if key == '$' {
            self.cancel();
            return Ok(());
        }
        if key == '\u{1b}' {
            if self.vehicle.input != Drive {
                self.vehicle.select(Drive);
            } else {
                self.cancel();
            }
            return Ok(());
        }
        ensure!(!self.mission.phase.finished(), "cannot drive after death");
        let world = &self.mission.world;
        let vehicles = VehicleMenu::listed(world);
        let v = vehicles.get(menu.vehicle).copied();
        if let Some(tab) = [Build, Extend, Fold, Unfold]
            .into_iter()
            .find(|tab| tab.key() == key)
        {
            ensure!(
                world.vehicle_assembly_enabled()
                    && VehicleMenu::hands_free(world)
                    && (tab.independent() || v.is_some()),
                "assembly unavailable"
            );
            menu.select(tab);
            return Ok(());
        }
        ensure!(menu.input.independent() || v.is_some(), "no vehicle nearby");
        match key {
            'w' | 'a' | 's' | 'd' if menu.input.targeted() => menu.direction = Some(key),
            '^' if menu.input == Extend && world.vehicle_decks_enabled() => {
                menu.direction = Some(key);
            }
            'g' if menu.input.independent() => menu.select(Drive),
            '[' | ']' if !vehicles.is_empty() => {
                let len = vehicles.len();
                let vehicle = (menu.vehicle + if key == '[' { len - 1 } else { 1 }) % len;
                *menu = VehicleMenu {
                    vehicle,
                    ..Default::default()
                };
            }
            '<' | '>' if menu.input == Store => {
                let count = world.cargo_holds(v.context("no vehicle nearby")?.id).len();
                ensure!(count > 0, "no cargo compartments");
                let current = menu.hold.map_or(0, |i| i + 1);
                let next = (current + if key == '>' { 1 } else { count }) % (count + 1);
                menu.hold = next.checked_sub(1);
                menu.typing = false;
            }
            '<' | '>' if matches!(menu.input, Install | Extend) => {
                // Offer reachable base items. The regular work command still
                // checks support, tools, skills and charges on confirmation.
                let available: std::collections::BTreeSet<_> = world
                    .instances()
                    .filter(|it| {
                        !it.equipped && it.position.map_or(true, |at| world.can_access_items(at))
                    })
                    .map(|it| world.item_id(it.kind))
                    .collect();
                let choices: Vec<_> = world
                    .map()
                    .catalog()
                    .vehicle_catalog()?
                    .parts()
                    .iter()
                    .filter(|(id, part)| {
                        id.len() <= 80
                            && id.chars().all(part_char)
                            && available.contains(part.item.as_str())
                            && part
                                .requirements
                                .get("install")
                                .is_some_and(|r| r.is_object())
                            && (menu.input == Extend) == (part.location == "structure")
                    })
                    .map(|(id, _)| id)
                    .collect();
                ensure!(!choices.is_empty(), "no suitable part in reach");
                let n = choices.len();
                let current = choices.iter().position(|&id| *id == menu.part);
                let index = if key == '>' {
                    current.map_or(0, |i| (i + 1) % n)
                } else {
                    current.map_or(n - 1, |i| (i + n - 1) % n)
                };
                menu.part = choices[index].clone();
                menu.typing = false;
            }
            '/' if matches!(menu.input, Install | Extend) => {
                menu.part.clear();
                menu.editing = true;
                menu.typing = false;
            }
            '-' if world.tank_liquids_enabled() && v.is_some() => menu.select(Tanks),
            '=' if world.vehicle_cables_enabled() && v.is_some() => menu.select(Cables),
            'j' if menu.input == Drive => {
                let id = v.context("no vehicle nearby")?.id;
                ensure!(
                    world.compartment_cooling_enabled()
                        && VehicleMenu::coolers(world, id).next().is_some(),
                    "no individual cooling controls"
                );
                menu.select(Coolers);
            }
            'j' | 'k' if menu.input != Drive => {
                let len = menu.len(world, v).max(1);
                menu.index = (menu.index + if key == 'k' { len - 1 } else { 1 }) % len;
                menu.typing = false;
                menu.amount = None;
            }
            '0'..='9' if menu.input != Drive => menu.number(key, menu.len(world, v))?,
            '*' if menu.input.transfer() && menu.len(world, v) > 0 => {
                menu.amount = Some(0);
                menu.typing = false;
            }
            '\u{8}' if menu.amount.is_some() => {
                menu.amount = menu.amount.filter(|&n| n > 0).map(|n| n / 10)
            }
            '.' | 'w' | 's' | 'a' | 'd' | '7' | '9' | '1' | '3' | '5' | 'b' | 'e' | 'l' | 'y'
            | 'k' | '0' | '<' | '>'
                if key == '.' || menu.input == Drive =>
            {
                let command = menu.command(key);
                // Work on somebody else's vehicle. Putting cargo in is free.
                let claimed = v
                    .filter(|_| !menu.input.independent() && menu.input != Store)
                    .map(|v| v.id)
                    .filter(|&id| world.vehicle_claimant(id).is_some());
                let question = claimed
                    .and_then(|id| world.vehicle_theft_question(id))
                    .map(str::to_owned);
                if let Some(owner) = question.filter(|_| self.theft_answer.is_none()) {
                    match world.thief_mode() {
                        ThiefMode::Always => {}
                        ThiefMode::Never => {
                            self.refuse_theft(&owner);
                            return Ok(());
                        }
                        ThiefMode::Ask => {
                            self.ask_theft(Held::Vehicle { key }, &owner);
                            return Ok(());
                        }
                    }
                }
                let answer = self.theft_answer.take();
                if answer == Some('v') {
                    self.cancel();
                    self.commands.truncate(self.committed);
                    self.commands.push_str(&command);
                    self.commands.push('v');
                    self.commit_setting();
                    return Ok(());
                }
                let (drove, rode) = (
                    self.mission.world.boarded_vehicle().is_some()
                        && !self.mission.world.passenger_only(),
                    self.mission.world.rider(),
                );
                let look = super::rest::Look::new(&self.mission.world);
                if let Err(err) = self.mission.use_vehicle(menu, key) {
                    if let Some(why) = err.downcast_ref::<crt_core::vehicles::ClimbRefusal>() {
                        // As for a door that stays shut: the words are the
                        // answer, and no time passes.
                        let message = flight::refusal(&self.mission.world, why);
                        self.observe_message(message);
                        return Ok(());
                    }
                    if let Some(why) = err.downcast_ref::<crt_core::vehicles::DriveRefusal>() {
                        if self.mode == Mode::Vehicle {
                            menu.blocked = true;
                            menu.refused = Some(key);
                        }
                        let pedal_only = self
                            .mission
                            .world
                            .boarded_vehicle()
                            .is_some_and(|v| self.mission.world.vehicle_is_pedal_only(v.id));
                        return Err(crate::controls::panels::Said(drive_refusal_for(
                            why, pedal_only,
                        ))
                        .into());
                    }
                    if self.mode == Mode::Vehicle {
                        menu.blocked = true;
                        menu.refused = Some(key);
                    }
                    return Err(err);
                }
                // A walking guide can point at a different lane or a stair
                // left behind when the whole vehicle changes maps.
                if self.mission.native_driver() {
                    self.guide_exit = None;
                    self.guide_stair = None;
                    self.guide = false;
                }
                self.cancel();
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str(&command);
                self.commands.extend(answer);
                if let Some(id) = claimed {
                    self.mission.world.meddle_with_vehicle(id);
                }
                self.commit_commands();
                if drove && !matches!(key, '.' | 'l' | 'y' | 'k' | '0') {
                    self.count_elapsed();
                }
                if matches!(key, '<' | '>') {
                    self.tell_climb(key == '<');
                }
                self.tell_wheel(key, drove, rode);
                self.tell_rolled();
                self.follow_work(look, Default::default());
            }
            _ => {
                ensure!(v.is_some(), "no vehicle nearby");
                let tab = [
                    Drive, Store, Take, Refuel, Charge, Discharge, Repair, Remove, Install,
                ]
                .into_iter()
                .find(|i| i.key() == key)
                .context("choose a vehicle action")?;
                menu.select(tab);
            }
        }
        Ok(())
    }
}

pub(super) fn drive_refusal(why: &crt_core::vehicles::DriveRefusal) -> crate::messages::Message {
    use crt_core::vehicles::DriveRefusal::*;
    let (ko, en) = match why {
        PassengerOnly => (
            "조수석에는 조종 장치가 없습니다.",
            "Passenger seat has no driving controls.",
        ),
        Grabbed => ("먼저 붙잡힌 상태에서 벗어나세요.", "Break the grab first."),
        BrakeFirst => ("먼저 차량을 정지하세요.", "Stop the vehicle first."),
        OutOfRange => (
            "차량이 원격 제어 범위를 벗어났습니다.",
            "Vehicle is out of remote range.",
        ),
        BoatOnDeepWater => (
            "깊은 물 위에서는 이 배를 조종할 수 없습니다.",
            "Cannot operate this boat on deep water.",
        ),
        NoDriversSeat => (
            "사용할 수 있는 운전석이 없습니다.",
            "No working driver's seat.",
        ),
        SeatOccupied => (
            "누군가 운전석에 있습니다.",
            "Someone is in the driver's seat.",
        ),
        EngineRunning => (
            "내리기 전에 먼저 시동을 끄세요.",
            "Stop the engine before leaving.",
        ),
        EngineUnavailable => (
            "시동을 걸 수 있는 엔진이 없습니다.",
            "No working engine is available.",
        ),
        EngineStopped => (
            "시동이 이미 꺼져 있습니다.",
            "The engine is already stopped.",
        ),
        RotorsAloft => (
            "로터가 기체를 공중에 띄우고 있어 시동을 끌 수 없습니다.",
            "The rotors keep the vehicle aloft.",
        ),
        Stationary => (
            "차량이 이미 정지해 있습니다.",
            "The vehicle is already stationary.",
        ),
        EngineOff => ("먼저 시동을 켜야 합니다.", "Start the engine first."),
        InsufficientWheels => (
            "바퀴 지지가 부족해 지상에서 이동할 수 없습니다.",
            "Insufficient wheel support to move on the ground.",
        ),
        NoMovement => (
            "차량이 정지해 있어 움직일 수 없습니다. 먼저 가속하거나 후진하세요.",
            "No movement requested. Accelerate or reverse first.",
        ),
        CannotRoll => ("이 차량은 굴러갈 수 없습니다.", "The vehicle cannot roll."),
        NoSteering => ("조향할 수 없습니다.", "Steering is unavailable."),
        AlignCardinalBorder => (
            "지역 경계를 넘기 전에 동·서·남·북 중 한 방향으로 정렬하세요.",
            "Align straight (N/S/E/W) before crossing the area boundary.",
        ),
        OutOfFuel => (
            "연료나 배터리가 부족합니다.",
            "Not enough fuel or battery power.",
        ),
    };
    crate::messages::Message::new(crate::view::marks::Tone::Warn, ko, en)
}

fn drive_refusal_for(
    why: &crt_core::vehicles::DriveRefusal,
    pedal_only: bool,
) -> crate::messages::Message {
    use crt_core::vehicles::DriveRefusal::*;
    if pedal_only {
        let pair = match why {
            EngineRunning => Some((
                "내리기 전에 먼저 페달을 멈추세요.",
                "Stop pedaling before leaving.",
            )),
            EngineStopped => Some(("이미 멈춰 있습니다.", "Already stopped.")),
            EngineOff => Some(("먼저 페달을 밟아야 합니다.", "Start pedaling first.")),
            _ => None,
        };
        if let Some((ko, en)) = pair {
            return crate::messages::Message::new(crate::view::marks::Tone::Warn, ko, en);
        }
    }
    drive_refusal(why)
}

impl Session<'_> {
    /// Say that the wheel was let go or taken.
    fn tell_wheel(&mut self, key: char, drove: bool, rode: bool) {
        let world = &self.mission.world;
        let rolls = world.boarded_vehicle().is_some_and(|v| v.speed != 0);
        let (ko, en) = if key == '0' && drove && rolls {
            (
                "운전대를 놓았습니다. 차량은 계속 굴러갑니다.",
                "You let go of the controls. The vehicle rolls on.",
            )
        } else if key == '0' && drove {
            ("운전대를 놓습니다.", "You let go of the controls.")
        } else if key == 'b' && rode && !world.passenger_only() {
            (
                "차량의 조종간을 붙잡습니다.",
                "You take control of the vehicle.",
            )
        } else {
            return;
        };
        self.tell(Message::new(Tone::Good, ko, en));
    }

    /// What happened to a vehicle that nobody drives: the worst of it.
    pub(super) fn tell_rolled(&mut self) {
        if self.tell_plunge() {
            return;
        }
        let Some(news) = self.mission.world.rolled() else {
            return;
        };
        let (tone, ko, en) = if news.collision {
            (
                Tone::Warn,
                "차량이 장애물에 부딪혔습니다.",
                "The vehicle hits an obstacle.",
            )
        } else if news.mine {
            (
                Tone::Warn,
                "바퀴 아래에서 함정이 작동했습니다.",
                "A trap goes off under the wheels.",
            )
        } else if news.edge.is_some() {
            (
                Tone::Warn,
                "차량이 지역 경계에서 멈췄습니다.",
                "The vehicle stops at the edge of the area.",
            )
        } else if news.stopped {
            (
                Tone::Good,
                "차량이 멈췄습니다.",
                "The vehicle comes to a stop.",
            )
        } else {
            return;
        };
        self.tell(Message::new(tone, ko, en));
    }
}

/// Cutting the retained history through an install must skip the whole id,
/// including underscores and literal r, while leaving following actions intact.
#[test]
fn diagnostic_tail_cannot_split_a_part_id() {
    use super::{history_offset, COMMAND_TAIL};
    let command = "$]i17/horn_bicycle..";
    for cut in 1..command.len() {
        let suffix = "w".repeat(COMMAND_TAIL - command.len() + cut);
        let commands = format!("{command}{suffix}");
        assert_eq!(&commands[history_offset(&commands)..], suffix);
    }
}

/// Cycle cruise target speed (off -> +1 -> +2 -> +3 -> +4 -> -1 -> -2 -> off).
pub(super) const CRUISE: Device = Device {
    number: 190,
    moving: true,
    mounts: |game, v| {
        let at_wheel = game.world.is_aboard(v.id) && !game.world.passenger_only()
            || game.world.vehicle_remote_controlled(v.id);
        (game.world.cruise_enabled() && at_wheel)
            .then_some(None)
            .into_iter()
            .collect()
    },
    row: |game, v, _, lang| {
        let state = match game.world.vehicle_cruise(v.id) {
            Some(speed) => format!("{speed:+}"),
            None => lang.text("끔", "off").into(),
        };
        DeviceRow {
            name: lang.text("순항 제어", "Cruise control").into(),
            state,
            detail: lang
                .text(
                    "매 턴 목표 속도로 맞추고 연료를 씁니다.",
                    "Matches target speed each turn using fuel.",
                )
                .into(),
            enabled: true,
        }
    },
    act: |game, id, _, deed| {
        if *deed == Deed::Act('c') {
            game.world.toggle_vehicle_cruise(id)?;
            return Ok(Step::Changed);
        }
        ensure!(*deed == Deed::Act('.'), "no such action");
        let next = match game.world.vehicle_cruise(id) {
            None => Some(1),
            Some(0) if game.world.cruise_pedal_target(id).is_some() => Some(1),
            Some(1) => Some(2),
            Some(2) => Some(3),
            Some(3) => Some(4),
            Some(4) => Some(-1),
            Some(-1) => Some(-2),
            _ => None,
        };
        game.world.set_vehicle_cruise(id, next)?;
        Ok(Step::Changed)
    },
};

/// Toggle parking brake hold on a vehicle (`#247`, BN `brake_hold`).
pub(super) const BRAKE_HOLD: Device = Device {
    number: 193,
    moving: true,
    mounts: |game, v| {
        let accessible = game.world.boarded_vehicle().map_or(true, |b| b.id == v.id)
            && !game.world.passenger_only()
            || game.world.vehicle_remote_controlled(v.id);
        (game.world.brake_hold_enabled() && accessible)
            .then_some(None)
            .into_iter()
            .collect()
    },
    row: |game, v, _, lang| {
        let on = game.world.vehicle_brake_hold(v.id);
        DeviceRow {
            name: lang.text("브레이크 고정", "Brake hold").into(),
            state: lang
                .text(if on { "켬" } else { "끔" }, if on { "on" } else { "off" })
                .into(),
            detail: lang
                .text(
                    "시동이 꺼진 주차 상태에서 차량을 밀기 어렵게 고정합니다.",
                    "Resists pushing or rolling while parked with the engine off.",
                )
                .into(),
            enabled: true,
        }
    },
    act: |game, id, _, deed| {
        ensure!(*deed == Deed::Act('.'), "no such action");
        game.world.toggle_vehicle_brake_hold(id)?;
        Ok(Step::Changed)
    },
};

/// Set an explicit cruise target speed (`-2..=4` squares/turn, `#247`).
pub(super) const CRUISE_SPEED: Device = Device {
    number: 194,
    moving: true,
    mounts: |game, v| {
        let at_wheel = game.world.is_aboard(v.id) && !game.world.passenger_only()
            || game.world.vehicle_remote_controlled(v.id);
        (game.world.cruise_enabled() && at_wheel)
            .then_some(None)
            .into_iter()
            .collect()
    },
    row: |game, v, _, lang| {
        let state = match game.world.vehicle_cruise(v.id) {
            Some(speed) => format!("{speed:+}"),
            None => lang.text("끔", "off").into(),
        };
        DeviceRow {
            name: lang
                .text("자동 주행 속도 조정", "Adjust autodrive speed")
                .into(),
            state,
            detail: lang
                .text(
                    "-2~4 칸/턴 목표 속도를 입력합니다 (0 또는 비우면 끔).",
                    "Enter target speed -2..=4 tiles/turn (0 or empty turns off).",
                )
                .into(),
            enabled: true,
        }
    },
    act: |game, id, _, deed| match deed {
        Deed::Act('.') => Ok(Step::Text {
            field: "cruise-speed",
            label: (
                "목표 속도 (-2~4 칸/턴, 0=끔)",
                "Target speed (-2..=4 tiles/turn, 0=off)",
            ),
            text: game
                .world
                .vehicle_cruise(id)
                .map_or_else(String::new, |s| s.to_string()),
            limit: 3,
        }),
        Deed::Text { field, text } if field == "cruise-speed" => {
            let trimmed = text.trim();
            let target = if trimmed.is_empty() || trimmed == "0" {
                None
            } else {
                let n: i8 = trimmed.parse().context("enter a speed from -2 to 4")?;
                ensure!((-2..=4).contains(&n), "enter a speed from -2 to 4");
                (n != 0).then_some(n)
            };
            game.world.set_vehicle_cruise(id, target)?;
            Ok(Step::Changed)
        }
        _ => bail!("no such action"),
    },
};

/// Toggle autopilot mode on a vehicle with AUTOPILOT + electronics.
/// On Wave 19 (`VEH_PATROL`), cycles Off -> Follow -> Patrol -> Off when a
/// `VEHICLE_PATROL` zone lies within 60 squares.
pub(super) const AUTOPILOT: Device = Device {
    number: 191,
    moving: true,
    mounts: |game, v| {
        let has = game.world.cruise_enabled() && game.world.vehicle_has_autopilot(v.id);
        has.then_some(None).into_iter().collect()
    },
    row: |game, v, _, lang| {
        use crt_core::vehicles::AutopilotMode;
        let state = match game.world.vehicle_autopilot_mode(v.id) {
            AutopilotMode::Off => lang.text("끔", "off"),
            AutopilotMode::Follow => lang.text("추적", "follow"),
            AutopilotMode::Patrol => lang.text("순찰", "patrol"),
        };
        let has_patrol = game.world.vehicle_patrol_zone(v.id).is_some();
        let detail = if has_patrol {
            lang.text(
                "추적 또는 순찰 구역 순찰을 켭니다.",
                "Follows you or patrols the nearby zone.",
            )
        } else {
            lang.text(
                "추적을 켜면 빈 차량이 따라옵니다.",
                "Follows you when unmanned.",
            )
        };
        DeviceRow {
            name: lang.text("자동 조종", "Autopilot").into(),
            state: state.into(),
            detail: detail.into(),
            enabled: true,
        }
    },
    act: |game, id, _, deed| {
        use crt_core::vehicles::AutopilotMode;
        ensure!(*deed == Deed::Act('.'), "no such action");
        match game.world.vehicle_autopilot_mode(id) {
            AutopilotMode::Off => {
                game.world
                    .set_vehicle_autopilot(id, AutopilotMode::Follow, None, None)?;
            }
            AutopilotMode::Follow if game.world.vehicle_patrol_zone(id).is_some() => {
                game.world.start_vehicle_patrol(id)?;
            }
            _ => {
                game.world
                    .set_vehicle_autopilot(id, AutopilotMode::Off, None, None)?;
            }
        }
        Ok(Step::Changed)
    },
};

/// Toggle remote control link on a vehicle with REMOTE_CONTROLS.
pub(super) const REMOTE: Device = Device {
    number: 192,
    moving: true,
    mounts: |game, v| {
        let has = game.world.cruise_enabled() && game.world.vehicle_has_remote(v.id);
        has.then_some(None).into_iter().collect()
    },
    row: |game, v, _, lang| {
        let on = game.world.vehicle_remote_controlled(v.id);
        let controller = game.world.remote_controller_item();
        let implant = if on {
            game.world.bionic_active("bio_remote")
        } else {
            controller.is_none() && game.world.has_bionic("bio_remote")
        };
        let ready = on
            || controller.is_some()
            || implant
                && game.world.bionic_power_j() >= 1_000
                && !game.world.bionic_active("bio_remote");
        DeviceRow {
            name: lang.text("원격 조작", "Remote control").into(),
            state: if on {
                lang.text("켜짐", "on").into()
            } else {
                lang.text("끔", "off").into()
            },
            detail: if implant {
                lang.text(
                    "내장 조종기로 연결합니다. 연결에 1 kJ.",
                    "Built-in controller. Link costs 1 kJ.",
                )
                .into()
            } else {
                lang.text(
                    "원격 조종기로 밖에서 운전합니다.",
                    "Drives remotely with a controller.",
                )
                .into()
            },
            enabled: ready,
        }
    },
    act: |game, id, _, deed| {
        ensure!(*deed == Deed::Act('.'), "no such action");
        if game.world.vehicle_remote_controlled(id) {
            game.world.stop_remote_control(id)?;
        } else if let Some(item) = game.world.remote_controller_item() {
            game.world.start_remote_control(id, item)?;
        } else {
            game.world.start_bionic_remote(id)?;
        }
        Ok(Step::Changed)
    },
};

#[cfg(test)]
mod tests;
