//! The same commands drive the map and vehicle console. Only successful
//! actions are recorded. Cargo and batteries retain their physical item ids.

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    vehicles::{Vehicle, VehicleAction, VehicleWork},
    ItemInstance, World,
};
use serde::{Deserialize, Serialize};

use super::{Mode, Session};
use crate::mission::{Mission, Phase};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VehicleInput {
    #[default]
    Drive,
    Store,
    Take,
    Refuel,
    Charge,
    Discharge,
    Repair,
    Remove,
    Install,
}

impl VehicleInput {
    fn key(self) -> char {
        use VehicleInput::*;
        match self {
            Drive => 'g',
            Store => 'o',
            Take => 't',
            Refuel => 'f',
            Charge => 'c',
            Discharge => 'u',
            Repair => 'm',
            Remove => 'x',
            Install => 'i',
        }
    }

    pub fn work(self) -> bool {
        matches!(self, Self::Repair | Self::Remove | Self::Install)
    }
    pub fn transfer(self) -> bool {
        matches!(self, Self::Refuel | Self::Charge | Self::Discharge)
    }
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
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VehicleMenu {
    pub vehicle: usize,
    pub input: VehicleInput,
    pub index: usize,
    pub amount: Option<u32>,
    pub part: String,
    pub editing: bool,
    typing: bool,
    #[serde(skip)]
    pub blocked: bool,
}

impl VehicleMenu {
    pub fn nearby<'a>(world: &'a World) -> Vec<&'a Vehicle> {
        if let Some(v) = world.boarded_vehicle() {
            return vec![v];
        }
        let here = world.player();
        world
            .vehicles()
            .filter(|v| {
                v.zone == world.active_zone()
                    && v.parts
                        .iter()
                        .filter_map(|part| v.position(part.offset))
                        .any(|p| p.x.abs_diff(here.x) <= 1 && p.y.abs_diff(here.y) <= 1)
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
                    world.contents(it.id).is_some()
                        && it.position.map_or(true, |p| world.can_access_items(p))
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

    fn len(&self, world: &World, v: &Vehicle) -> usize {
        if self.input.work() {
            v.parts.len()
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
        let vehicles = Self::nearby(world);
        let Some(v) = vehicles.get(self.vehicle) else {
            return vehicles.is_empty() && *self == Self::default();
        };
        let count = self.len(world, v);
        self.index < count.max(1)
            && (!self.typing || (count > 0 && self.amount.is_none() && !self.editing))
            && (self.amount.is_none() || (count > 0 && self.input.transfer()))
            && (self.input != VehicleInput::Refuel
                || self.amount.unwrap_or_default() <= u32::from(u16::MAX))
            && (self.input == VehicleInput::Install || (self.part.is_empty() && !self.editing))
            && self.part.len() <= 80
            && self.part.chars().all(part_char)
    }

    fn select(&mut self, input: VehicleInput) {
        *self = Self {
            vehicle: self.vehicle,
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
                n > 0 && (self.input != VehicleInput::Refuel || n <= u32::from(u16::MAX)),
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
            command.push_str(&(self.index + 1).to_string());
            if self.input == VehicleInput::Install {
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
    let (row, input) = command
        .trim_start_matches(']')
        .strip_prefix('i')?
        .split_once('/')?;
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

    fn use_vehicle(&mut self, menu: &VehicleMenu, key: char) -> Result<()> {
        use VehicleInput::*;
        let v = *VehicleMenu::nearby(&self.world)
            .get(menu.vehicle)
            .context("no vehicle nearby")?;
        let id = v.id;
        let report = if menu.input.work() {
            let work = match menu.input {
                Repair => VehicleWork::Repair(menu.index),
                Remove => VehicleWork::Remove(menu.index),
                _ => {
                    ensure!(!menu.part.is_empty(), "enter a vehicle part id");
                    VehicleWork::Install {
                        part: menu.part.clone(),
                        offset: v.parts.get(menu.index).context("invalid mount")?.offset,
                    }
                }
            };
            let mut next = self.world.clone();
            let result = next.vehicle_work(
                id,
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
                    'b' => {
                        if self.world.boarded_vehicle().is_some() {
                            Exit
                        } else {
                            Board
                        }
                    }
                    'e' => {
                        if v.engine_on {
                            Stop
                        } else {
                            Start
                        }
                    }
                    'l' => ToggleLights,
                    '5' => Brake,
                    'w' | 's' | 'a' | 'd' | '.' => Drive {
                        steer: i8::from(key == 'd') - i8::from(key == 'a'),
                        throttle: i8::from(key == 'w') - i8::from(key == 's'),
                    },
                    _ => bail!("unknown driving action"),
                }
            } else {
                let item = menu
                    .items(&self.world, v)
                    .get(menu.index)
                    .context("no eligible item")?
                    .id;
                ensure!(menu.amount != Some(0), "enter an amount");
                let amount = menu.amount.unwrap_or(u32::MAX);
                match menu.input {
                    Store => VehicleAction::Store(item),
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
            if matches!(action, VehicleAction::Drive { .. } | VehicleAction::Brake) {
                self.drive(action)?
            } else {
                self.world.vehicle_action(id, action)?
            }
        };
        self.clear_work_reports();
        self.campaign.as_mut().expect("campaign").vehicle_report = Some(VehicleFeedback {
            id,
            input: menu.input,
            moves: report.elapsed,
            moved: report.moved,
            collision: report.collision,
            transferred: report.transferred,
            produced: report.produced.len(),
        });
        self.last = None;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        Ok(())
    }
}

impl Session<'_> {
    pub(crate) fn vehicle_info(&self) -> serde_json::Value {
        use serde_json::json;
        let world = &self.mission.world;
        let menu = &self.vehicle;
        let nearby = VehicleMenu::nearby(world);
        let mut info = json!(menu);
        info["nearby"] = json!(nearby.iter().map(|v| v.id).collect::<Vec<_>>());
        if let Some(v) = nearby.get(menu.vehicle) {
            info["selected"] = json!(v.id);
            info["capacity"] = json!(world.vehicle_capacity(v.id));
            info["storage"] = json!(world.vehicle_storage(v.id));
            info["rows"] = json!(menu.len(world, v));
            if menu.input.work() {
                info["mount"] = json!(v.parts.get(menu.index));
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
        if menu.editing {
            match key {
                '.' | '/' => menu.editing = false,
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
        ensure!(!self.mission.phase.finished(), "cannot drive after death");
        let world = &self.mission.world;
        let vehicles = VehicleMenu::nearby(world);
        let v = *vehicles.get(menu.vehicle).context("no vehicle nearby")?;
        match key {
            '[' | ']' => {
                let len = vehicles.len();
                let vehicle = (menu.vehicle + if key == '[' { len - 1 } else { 1 }) % len;
                *menu = VehicleMenu {
                    vehicle,
                    ..Default::default()
                };
            }
            '/' if menu.input == Install => {
                menu.part.clear();
                menu.editing = true;
                menu.typing = false;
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
            '.' | 'w' | 's' | 'a' | 'd' | '5' | 'b' | 'e' | 'l'
                if key == '.' || menu.input == Drive =>
            {
                let command = menu.command(key);
                if let Err(err) = self.mission.use_vehicle(menu, key) {
                    if self.mode == Mode::Vehicle {
                        menu.blocked = true;
                    }
                    return Err(err);
                }
                self.cancel();
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str(&command);
                self.commit_commands();
            }
            _ => {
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
