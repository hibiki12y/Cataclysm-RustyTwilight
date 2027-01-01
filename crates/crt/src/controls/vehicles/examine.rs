//! Only the parts at the examined mount contribute actions. Keep the vehicle
//! id and map square across redraws and saves, never an index into nearby cars.
use super::*;
use crate::controls::{
    look::{Key, EXAMINE},
    panels::{action_letter, Page},
};
use crt_core::Point;

#[cfg(test)]
mod tests;

impl PanelMenu {
    pub(in crate::controls) fn examined_vehicle(&self) -> Option<(u32, Point)> {
        if self.id != EXAMINE.id {
            return None;
        }
        self.vehicle_page()
    }

    pub(super) fn vehicle_page(&self) -> Option<(u32, Point)> {
        let [Page { key, row: 0 }] = self.pages.as_slice() else {
            return None;
        };
        match Key::read(*key)? {
            Key::Vehicle(id, at) => Some((id, at)),
            _ => None,
        }
    }

    /// A mend screen can only come from a plan anchored at a vehicle.
    pub(in crate::controls) fn valid_mending(&self) -> bool {
        !self.vehicle_mending
            || self.id == DEVICE_LIST.id
                && self.vehicle_page().is_some()
                && self.cursor.is_none()
                && self.edit.as_ref().map_or(true, |edit| edit.is_filter())
    }

    /// E and the plan's m carry a mount into the device panel. A stale mount must
    /// not silently turn that panel back into the list of all nearby cars.
    pub(super) fn device_vehicles<'g>(&self, game: &'g Session) -> Vec<&'g Vehicle> {
        let world = &game.mission.world;
        if !self.valid_mending() {
            return Vec::new();
        }
        if self.id != DEVICE_LIST.id || self.pages.is_empty() {
            return VehicleMenu::nearby(world);
        }
        let Some((id, at)) = self.vehicle_page() else {
            return Vec::new();
        };
        if !game.mission.scenario_world() || world.boarded_vehicle().is_some_and(|v| v.id != id) {
            return Vec::new();
        }
        game.vehicle_examine_target(id, at)
            .filter(|v| {
                if self.vehicle_mending {
                    v.speed == 0
                } else {
                    working_at(world, v, at, "CTRL_ELECTRONIC")
                }
            })
            .into_iter()
            .collect()
    }

    pub(in crate::controls) fn valid_device_scope(&self, game: &Session) -> bool {
        if !self.valid_mending() {
            return false;
        }
        self.id != DEVICE_LIST.id
            || self.pages.is_empty()
            || self.device_vehicles(game).into_iter().any(|v| {
                device_rows(&game.mission, v, self.vehicle_mending).any(|(device, part)| {
                    self.row
                        .map_or(true, |row| row == 0 || row == device_id(v, device, part))
                })
            })
    }
}

pub(super) fn working_at(world: &World, v: &Vehicle, at: Point, flag: &str) -> bool {
    let Ok(data) = world.map().catalog().vehicle_catalog() else {
        return false;
    };
    v.parts.iter().any(|part| {
        part.hp > 0
            && v.position(part.offset) == Some(at)
            && data
                .parts()
                .get(&part.part)
                .is_some_and(|def| def.flags.contains(flag))
    })
}

fn fitting_at(game: &Mission, v: &Vehicle, at: Point, device: &Device) -> Option<u64> {
    (device.mounts)(game, v)
        .into_iter()
        .flatten()
        .find_map(|part| {
            let p = v.parts.get(part)?;
            (p.hp > 0 && v.position(p.offset) == Some(at)).then(|| device_id(v, device, Some(part)))
        })
}

impl Session<'_> {
    pub(in crate::controls) fn vehicle_examine_target(
        &self,
        id: u32,
        at: Point,
    ) -> Option<&Vehicle> {
        let world = &self.mission.world;
        let here = world.player();
        if here.x.abs_diff(at.x) > 1
            || here.y.abs_diff(at.y) > 1
            || world.map().at(at).is_none()
            || !world.can_see(at)
            || world.vehicle_wall(here, at)
            || world
                .boarded_vehicle()
                .is_some_and(|v| v.speed != 0 && here != at)
            || world.mutation_powered("SHELL2")
            || world.is_riding() && !world.ridden_animal().is_some_and(|mount| mount.is_mech())
        {
            return None;
        }
        world.vehicle_at(at).filter(|v| v.id == id)
    }

    pub(in crate::controls) fn vehicle_examination(
        &self,
        id: u32,
        at: Point,
        language: Language,
    ) -> ListPanel {
        let tr = |ko, en| language.text(ko, en);
        let mut list = ListPanel::new(EXAMINE.id, tr("행동 선택", "Select an action"));
        let world = &self.mission.world;
        let Some(v) = self.vehicle_examine_target(id, at) else {
            return list;
        };
        let title = language.vehicle_name(world, v);
        list.title = format!("{} · {title}", list.title);
        let details = self.examined_mount_parts(v, at, language);
        let working = |flag: &str| working_at(world, v, at, flag);
        let mut option = |key: char, label: &str| {
            list.rows.push(PanelRow {
                shortcut: Some(key),
                ..PanelRow::new(key as u64, [label])
            });
            if action_letter(key) {
                list.whole_action(key, label);
            }
        };
        option('e', tr("차량 조사", "Examine vehicle"));
        if let Some(label) = inspection::tracking_label(world, id, language) {
            option('K', label);
        }
        let accessible = world
            .boarded_vehicle()
            .map_or(true, |aboard| aboard.id == id);
        if accessible && working("CONTROLS") {
            if !world.passenger_only() {
                option('h', tr("핸드 브레이크 당기기", "Pull handbrake"));
            }
            option('v', tr("차량 조종", "Control vehicle"));
        }
        if accessible && world.brake_hold_enabled() && !world.passenger_only() {
            let on = world.vehicle_brake_hold(v.id);
            option(
                'b',
                tr(
                    if on {
                        "브레이크 고정: 켬"
                    } else {
                        "브레이크 고정: 끔"
                    },
                    if on {
                        "Brake hold: on"
                    } else {
                        "Brake hold: off"
                    },
                ),
            );
        }
        if accessible && working("CTRL_ELECTRONIC") && devices(&self.mission, v).next().is_some() {
            option(
                'E',
                tr("다중 전자기기 제어", "Control multiple electronics"),
            );
        }
        let (cargo, ground) = if v.speed == 0 {
            Self::vehicle_pickup_sources(world, at)
        } else {
            (false, false)
        };
        if cargo {
            option('g', tr("물건 줍기", "Get items"));
        }
        if ground && world.gaze().sees_items(at) {
            option('i', tr("지상에 놓인 물건 줍기", "Get items on the ground"));
        }
        if world.vehicle_assembly_enabled()
            && world.boarded_vehicle().is_none()
            && !world.vehicle_remote_controlled(id)
            && (v.converts_to.is_some()
                || world.map().catalog().vehicle_catalog().is_ok_and(|data| {
                    v.parts.iter().all(|p| {
                        data.parts()
                            .get(&p.part)
                            .is_some_and(|def| def.flags.contains("FOLDABLE"))
                    })
                }))
        {
            option('f', tr("차량 접기", "Fold vehicle"));
        }
        if accessible && v.speed == 0 {
            for (key, device, label) in [
                (
                    'G',
                    &fittings::CARRIER,
                    tr("동물 포획/해방", "Capture or release a creature"),
                ),
                (
                    'R',
                    &fittings::BIKE_RACK,
                    tr("차량을 싣기 / 내리기", "Load or unload a vehicle"),
                ),
                (
                    'H',
                    &fittings::HARNESS,
                    tr("목줄 채우기", "Harness an animal"),
                ),
            ] {
                if fitting_at(&self.mission, v, at, device).is_some() {
                    option(key, label);
                }
            }
        }
        list.rows[0].detail = details;
        list.action('.', tr("선택", "Select"));
        list
    }

    pub(in crate::controls) fn examined_mount_parts(
        &self,
        v: &Vehicle,
        at: Point,
        language: Language,
    ) -> String {
        v.parts
            .iter()
            .filter(|p| v.position(p.offset) == Some(at))
            .map(|p| {
                let name = language.vehicle_part_name(&self.mission.world, &p.part);
                if p.hp == 0 {
                    format!("{name} ({})", language.text("고장", "broken"))
                } else {
                    name.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub(in crate::controls) fn vehicle_examine_choice(
        &mut self,
        id: u32,
        at: Point,
        row: u64,
        action: char,
    ) -> Result<()> {
        // pick() already checked the live list. Enter names a physical row,
        // whereas a letter addresses the corresponding whole-list action.
        let key = if action == '.' {
            char::try_from(u32::try_from(row)?)?
        } else {
            action
        };
        let v = self
            .vehicle_examine_target(id, at)
            .context("that vehicle is out of reach")?;
        match key {
            'e' => self.inspect_vehicle(),
            'K' => self.track_vehicle(id),
            'g' | 'i' => self.begin_vehicle_pickup(Some(at), None, key == 'g'),
            'v' | 'h' | 'f' => {
                if key == 'h' && v.speed == 0 {
                    self.observe_message(crate::messages::Message::new(
                        crate::view::marks::Tone::Plain,
                        "이미 정지해 있습니다.",
                        "Already stopped.",
                    ));
                    return Ok(());
                }
                let index = VehicleMenu::nearby(&self.mission.world)
                    .iter()
                    .position(|v| v.id == id)
                    .context("no such vehicle nearby")?;
                self.begin_vehicle()?;
                self.vehicle.vehicle = index;
                match key {
                    'h' => self.vehicle_key('5'),
                    'f' => self.vehicle_key(VehicleInput::Fold.key()),
                    _ => Ok(()),
                }
            }
            'b' => {
                let row = device_id(v, &BRAKE_HOLD, None);
                self.begin(DEVICE_LIST.id, row, Deed::Act('.'))?;
                self.cancel();
                Ok(())
            }
            'E' => {
                self.open_panel(DEVICE_LIST.id)?;
                self.panel.pages.push(Page {
                    key: Key::Vehicle(id, at).id(),
                    row: 0,
                });
                Ok(())
            }
            'G' | 'R' | 'H' => {
                let device = match key {
                    'G' => &fittings::CARRIER,
                    'R' => &fittings::BIKE_RACK,
                    _ => &fittings::HARNESS,
                };
                let row =
                    fitting_at(&self.mission, v, at, device).context("no such fitting here")?;
                self.begin(DEVICE_LIST.id, row, Deed::Act('.'))
            }
            _ => bail!("choose a vehicle action"),
        }
    }
}
