//! Streamlined CBN-parity vehicle controls: 1-key `^` boards and starts a
//! stopped engine on the live map, or opens a concise `vehicle-controls` popup
//! when already driving or standing adjacent to external controls.

use anyhow::{bail, Context, Result};
use crt_core::{vehicles::Vehicle, Direction, Point, ThiefMode, World};

use super::{
    device_id, examine::working_at, handling, inspection::INSPECTION, Mode, PanelDef, PanelMenu,
    Session, VehicleInput, VehicleMenu, BRAKE_HOLD, CRUISE, CRUISE_SPEED, DEVICE_LIST, REMOTE,
};
use crate::{
    controls::{
        look::Key,
        panels::{Deed, Page, Said, Step},
        turrets,
    },
    messages::Message,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

/// Engine flags that run directly off muscle, animal power, or wind without a
/// motor starter.
const FREE_ENGINE_FLAGS: [&str; 4] = ["MUSCLE_LEGS", "MUSCLE_ARMS", "ANIMAL_CTRL", "WIND_POWERED"];

pub(crate) const CONTROLS: PanelDef = PanelDef {
    id: "vehicle-controls",
    key: None,
    label: ("차량 조종 장치", "Vehicle Controls"),
    available: |session| {
        let game = &session.mission;
        game.scenario_world()
            && !game.phase.finished()
            && game.campaign.is_some()
            && target_vehicle(&game.world).is_some()
    },
    open: |_| Step::Free,
    content: controls_list,
    choose: |_, _, _| bail!("choose a vehicle control"),
};

/// Working `CONTROLS` or `CONTROL_ANIMAL` mounted on `at`.
pub(super) fn controls_at(world: &World, v: &Vehicle, at: Point) -> bool {
    working_at(world, v, at, "CONTROLS") || working_at(world, v, at, "CONTROL_ANIMAL")
}

/// Returns `(has_any_engine, has_motor_engine)` across the vehicle and its decks.
fn engine_kinds(world: &World, v: &Vehicle) -> (bool, bool) {
    let Ok(data) = world.map().catalog().vehicle_catalog() else {
        return (false, false);
    };
    let animal_wave = crt_core::Wave::of_release("0.237.0")
        .is_some_and(|min| world.wave().is_some_and(|w| w >= min));
    let mut any = false;
    let mut motor = false;
    let mut scan = |deck: &Vehicle| {
        let hitched = animal_wave
            && world
                .vehicle_fittings(deck.id)
                .iter()
                .any(|f| f.kind == crt_core::vehicles::FittingKind::Harness && f.holds.is_some());
        for part in &deck.parts {
            if part.hp == 0 {
                continue;
            }
            let Some(def) = data.parts().get(&part.part) else {
                continue;
            };
            let animal_engine = hitched && def.fuels.iter().any(|f| f == "animal");
            if def.flags.contains("ENGINE") && (def.power > 0 || animal_engine) {
                any = true;
                if !FREE_ENGINE_FLAGS.iter().any(|f| def.flags.contains(*f)) {
                    motor = true;
                }
            }
        }
    };
    scan(world.lead_deck(v));
    if v.has_decks() {
        for deck in world.decks(v.id) {
            scan(deck);
        }
    }
    (any, motor)
}

/// Whether the vehicle has any working lamp across its decks or currently lit lights.
fn has_lights(world: &World, v: &Vehicle) -> bool {
    world.vehicle_has_lights(v.id)
}

/// Whether the vehicle can be offered for folding (matches `examine.rs`).
fn can_fold(world: &World, v: &Vehicle) -> bool {
    world.vehicle_assembly_enabled()
        && world.boarded_vehicle().is_none()
        && !world.vehicle_remote_controlled(v.id)
        && v.speed == 0
        && (v.converts_to.is_some()
            || world.map().catalog().vehicle_catalog().is_ok_and(|data| {
                v.parts.iter().all(|p| {
                    data.parts()
                        .get(&p.part)
                        .is_some_and(|def| def.flags.contains("FOLDABLE"))
                })
            }))
}

/// Active target vehicle for `vehicle-controls`: boarded, remotely driven,
/// standing on working controls, or adjacent to visible external controls.
pub(super) fn target_vehicle<'a>(world: &'a World) -> Option<&'a Vehicle> {
    if let Some(v) = world.boarded_vehicle() {
        return Some(v);
    }
    if let Some(id) = world
        .cruise_enabled()
        .then(|| world.remote_vehicle())
        .flatten()
    {
        if let Some(v) = world.vehicle(id) {
            return Some(v);
        }
    }
    let here = world.player();
    if let Some(v) = world
        .vehicle_at(here)
        .filter(|v| controls_at(world, v, here))
    {
        return Some(v);
    }
    Direction::ALL.into_iter().find_map(|dir| {
        let at = here.neighbor(dir)?;
        if !world.can_see(at) || world.vehicle_wall(here, at) {
            return None;
        }
        world.vehicle_at(at).filter(|v| controls_at(world, v, at))
    })
}

/// The best in-reach square on `v` for anchoring `INSPECTION` or `DEVICE_LIST`.
fn anchor_square(world: &World, v: &Vehicle) -> Option<Point> {
    let here = world.player();
    if world.vehicle_at(here).is_some_and(|at| at.id == v.id) {
        return Some(here);
    }
    let reachable = |p: Point| {
        here.x.abs_diff(p.x) <= 1
            && here.y.abs_diff(p.y) <= 1
            && world.can_see(p)
            && !world.vehicle_wall(here, p)
    };
    v.parts
        .iter()
        .filter_map(|p| v.position(p.offset))
        .find(|&p| reachable(p) && controls_at(world, v, p))
        .or_else(|| {
            v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .find(|&p| reachable(p))
        })
}

fn nearby_index(world: &World, id: u32) -> Option<usize> {
    VehicleMenu::nearby(world).iter().position(|v| v.id == id)
}

/// Match `web/sidebar.js` `vehicleSpeed(tiles)` so menu rows and HUD agree.
fn speed_kmh(tiles: i8) -> i32 {
    (f64::from(tiles) * 1.78816 * 3.6) as i32
}

pub(super) fn controls_list(session: &Session, _: &PanelMenu, lang: Language) -> ListPanel {
    let game = &session.mission;
    let world = &game.world;
    let tr = |ko: &'static str, en: &'static str| lang.text(ko, en);
    let mut list = ListPanel::new(CONTROLS.id, tr("차량 조종 장치", "Vehicle Controls"));
    let Some(v) = target_vehicle(world) else {
        return list;
    };
    list.title = format!("{} · {}", list.title, lang.vehicle_name(world, v));
    let aboard_driving =
        world.boarded_vehicle().is_some_and(|b| b.id == v.id) && !world.passenger_only();
    let remote = world.cruise_enabled() && world.remote_vehicle() == Some(v.id);
    let driving = aboard_driving || remote;
    let engine_on = world.lead_deck(v).engine_on;
    let (has_eng, _) = engine_kinds(world, v);
    let stopped = v.speed == 0;

    let mut push = |key: char, label: &str, state: String, detail: &str, enabled: bool| {
        list.rows.push(PanelRow {
            shortcut: Some(key),
            detail: detail.to_owned(),
            enabled,
            ..PanelRow::new(
                u64::from(key as u32),
                [format!("[{key}]"), label.to_owned(), state],
            )
        });
    };

    if driving {
        let detail = if aboard_driving && !stopped {
            tr(
                "차량은 관성으로 계속 굴러갑니다.",
                "The vehicle keeps rolling.",
            )
        } else {
            ""
        };
        push(
            'q',
            tr("운전대 놓기", "Let go of controls"),
            String::new(),
            detail,
            true,
        );
    }
    if aboard_driving {
        let detail = if stopped {
            tr(
                "시동을 끄고 바로 내릴 수 있습니다.",
                "Turns off engine and releases wheel.",
            )
        } else {
            tr("먼저 속도를 0으로 줄이세요.", "Stop the vehicle first.")
        };
        push(
            's',
            tr("운전 중지 (시동 끄고 운전대 놓기)", "Stop driving"),
            if stopped {
                String::new()
            } else {
                format!("{} km/h", speed_kmh(v.speed))
            },
            detail,
            stopped,
        );
    }
    if driving && has_eng {
        let label = if engine_on {
            tr("시동 끄기", "Turn off the engine")
        } else {
            tr("시동 켜기", "Turn on the engine")
        };
        push('e', label, String::new(), "", true);
    }
    if driving
        && (!stopped
            || world
                .cruise_pedal_target(v.id)
                .is_some_and(|speed| speed != 0))
    {
        push(
            'h',
            tr("핸드 브레이크 당기기", "Pull handbrake"),
            format!("{} km/h", speed_kmh(v.speed)),
            "",
            true,
        );
    }
    if has_lights(world, v) {
        let label = if world.vehicle_shines(v.id) {
            tr("전조등 끄기", "Turn off headlights")
        } else {
            tr("전조등 켜기", "Turn on headlights")
        };
        push('l', label, String::new(), "", true);
    }
    if driving && world.cruise_enabled() {
        let (label, state) = match world.vehicle_cruise(v.id) {
            Some(speed) => (
                tr("순항 제어 끄기", "Disable cruise control"),
                format!("{:+} km/h", speed_kmh(speed)),
            ),
            None => (tr("순항 제어 켜기", "Enable cruise control"), String::new()),
        };
        push('c', label, state, "", true);
        push(
            '1',
            tr("자동 주행 속도 조정", "Adjust vehicle autodrive speed"),
            world
                .vehicle_cruise(v.id)
                .map_or_else(String::new, |s| format!("{:+} km/h", speed_kmh(s))),
            "",
            true,
        );
    }
    if world.brake_hold_enabled() && (driving || !world.passenger_only()) {
        let on = world.vehicle_brake_hold(v.id);
        push(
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
            String::new(),
            "",
            true,
        );
    }
    if let Some(label) = super::inspection::tracking_label(world, v.id, lang) {
        push('K', label, String::new(), "", true);
    }
    if aboard_driving
        && world.autodrive_enabled()
        && engine_on
        && world.flight_report(v.id).map_or(true, |f| !f.flying)
    {
        push(
            'a',
            tr("자동 주행 (목적지 선택)", "Auto-drive to square"),
            String::new(),
            tr(
                "지도에서 목적지 칸을 고릅니다.",
                "Pick a destination on the map.",
            ),
            true,
        );
    }
    let engine_count = if world.engine_toggle_enabled() {
        world.vehicle_engines(v.id).len()
    } else {
        0
    };
    if engine_count > 0 && !world.passenger_only() {
        push(
            'y',
            tr("개별 엔진 제어", "Control individual engines"),
            format!("{engine_count}"),
            "",
            true,
        );
    }
    let device_count = super::devices(game, v).count();
    if device_count > 0 {
        push(
            'd',
            tr("전자기기 및 장치 제어", "Control electronics & devices"),
            format!("{device_count}"),
            "",
            true,
        );
    }
    if world.turrets_enabled() && !world.vehicle_turrets(v.id).is_empty() {
        let count = world.vehicle_turrets(v.id).len();
        push(
            't',
            tr("터렛 제어", "Turret controls"),
            format!("{count}"),
            "",
            true,
        );
    }
    if can_fold(world, v) {
        push(
            'f',
            tr("차량 접기", "Fold vehicle"),
            String::new(),
            "",
            true,
        );
    }
    if anchor_square(world, v).is_some() {
        push(
            'v',
            tr("차량 조사 및 개조", "Examine & modify vehicle"),
            String::new(),
            "",
            true,
        );
    }
    push(
        'm',
        tr("적재·주유·케이블 콘솔", "Cargo, refuel & cable console"),
        String::new(),
        "",
        true,
    );
    list.action('.', tr("선택", "Select"));
    list
}

impl Session<'_> {
    /// Entry point for `Command::Action { id: "control_vehicle" }` (`^`).
    /// Standing on working controls while not driving takes the wheel and
    /// starts a stopped engine in one action on the live map. Otherwise opens
    /// the concise `vehicle-controls` popup over the map.
    pub(in crate::controls) fn control_vehicle_action(&mut self) -> Result<()> {
        let world = &self.mission.world;
        let driving = world.boarded_vehicle().is_some() && !world.passenger_only();
        let remote = world.cruise_enabled() && world.remote_vehicle().is_some();
        if driving || remote {
            return self.open_panel(CONTROLS.id);
        }

        let here = world.player();
        let on_controls = world.can_take_wheel()
            || (world.boarded_vehicle().is_none()
                && world
                    .vehicle_at(here)
                    .is_some_and(|v| controls_at(world, v, here)));
        if !on_controls {
            if target_vehicle(world).is_some() {
                return self.open_panel(CONTROLS.id);
            }
            self.observe_message(Message::new(
                Tone::Warn,
                "여기에 차량 조종 장치가 없습니다.",
                "There are no vehicle controls here.",
            ));
            return Ok(());
        }

        if world.mutation_powered("SHELL2") {
            self.observe_message(Message::new(
                Tone::Warn,
                "등껍질에서 먼저 나오세요.",
                "Leave the shell first.",
            ));
            return Ok(());
        }
        if world.is_riding() {
            self.observe_message(Message::new(
                Tone::Warn,
                "먼저 탈것에서 내리세요.",
                "Dismount first.",
            ));
            return Ok(());
        }

        let v = world
            .boarded_vehicle()
            .or_else(|| world.vehicle_at(here))
            .context("no vehicle controls here")?;
        let id = v.id;
        let (has_eng, has_motor) = engine_kinds(world, v);
        let was_running = world.lead_deck(v).engine_on;
        let [name_ko, name_en] =
            [Language::Ko, Language::En].map(|lang| lang.vehicle_name(world, v).into_owned());
        let index = nearby_index(world, id).context("no vehicle nearby")?;

        // Respect ThiefMode before running any command.
        if let Some(owner) = world.vehicle_theft_question(id).map(str::to_owned) {
            if world.thief_mode() == ThiefMode::Never {
                self.refuse_theft(&owner);
                return Ok(());
            }
        }

        self.begin_vehicle()?;
        self.vehicle.vehicle = index;
        if let Err(err) = self.vehicle_key('b') {
            if self.mode == Mode::Vehicle {
                self.cancel();
            }
            return Err(err);
        }
        if self.theft.is_some() {
            return Ok(());
        }
        if self.mode == Mode::Vehicle {
            self.cancel();
        }
        if !self
            .mission
            .world
            .boarded_vehicle()
            .is_some_and(|b| b.id == id && !self.mission.world.passenger_only())
        {
            return Ok(());
        }

        if has_eng && !was_running {
            let idx = nearby_index(&self.mission.world, id).unwrap_or(0);
            self.begin_vehicle()?;
            self.vehicle.vehicle = idx;
            let started = self.vehicle_key('e');
            if self.theft.is_some() {
                return Ok(());
            }
            if self.mode == Mode::Vehicle {
                self.cancel();
            }
            match started {
                Ok(()) => {
                    let running = self
                        .mission
                        .world
                        .boarded_vehicle()
                        .is_some_and(|b| self.mission.world.lead_deck(b).engine_on);
                    if running {
                        let (ko, en) = if has_motor {
                            (
                                format!("시동을 걸고 {name_ko}의 운전대를 잡습니다."),
                                format!("You start the engine and take control of the {name_en}."),
                            )
                        } else {
                            (
                                format!("{name_ko}의 운전대를 잡습니다."),
                                format!("You take control of the {name_en}."),
                            )
                        };
                        self.tell(Message::new(Tone::Good, &ko, &en));
                    }
                }
                Err(_) => {
                    let ko = format!("{name_ko}의 운전대를 잡았지만 시동이 걸리지 않았습니다.");
                    let en =
                        format!("You take control of the {name_en}, but the engine doesn't start.");
                    self.tell(Message::new(Tone::Warn, &ko, &en));
                }
            }
        } else {
            let ko = format!("{name_ko}의 운전대를 잡습니다.");
            let en = format!("You take control of the {name_en}.");
            self.tell(Message::new(Tone::Good, &ko, &en));
        }
        Ok(())
    }

    /// Shortcut helper called from `panel_key` so `s` and `q` invoke their
    /// `vehicle-controls` rows instead of navigating or quitting.
    pub(in crate::controls) fn vehicle_controls_shortcut(&self, key: char) -> Option<PanelRow> {
        if self.panel.id != CONTROLS.id {
            return None;
        }
        crate::view::panels::current(self, Language::default())?
            .rows
            .into_iter()
            .find(|row| row.shortcut == Some(key))
    }

    /// Execute one choice from the `vehicle-controls` popup, delegating state
    /// changes to canonical `$` / panel commands for full replay determinism.
    pub(in crate::controls) fn vehicle_controls_choice(
        &mut self,
        row: u64,
        action: char,
    ) -> Result<()> {
        let key = if action == '.' {
            char::try_from(u32::try_from(row)?)?
        } else {
            action
        };
        let world = &self.mission.world;
        let v = target_vehicle(world).context("no vehicle controls here")?;
        let id = v.id;
        let aboard_driving =
            world.boarded_vehicle().is_some_and(|b| b.id == id) && !world.passenger_only();
        let remote = world.cruise_enabled() && world.remote_vehicle() == Some(id);
        let engine_on = world.lead_deck(v).engine_on;
        let stopped = v.speed == 0;
        let anchor = anchor_square(world, v);

        match key {
            'q' if aboard_driving => {
                let idx = nearby_index(world, id).context("no vehicle nearby")?;
                self.begin_vehicle()?;
                self.vehicle.vehicle = idx;
                self.vehicle_key('0')
            }
            'q' if remote => {
                let row_id = device_id(v, &REMOTE, None);
                self.begin(DEVICE_LIST.id, row_id, Deed::Act('.'))?;
                self.cancel();
                Ok(())
            }
            's' if aboard_driving => {
                if !stopped {
                    return Err(Said(Message::new(
                        Tone::Warn,
                        "먼저 속도를 0으로 줄이세요.",
                        "Stop the vehicle first.",
                    ))
                    .into());
                }
                if engine_on {
                    let idx = nearby_index(&self.mission.world, id).context("no vehicle nearby")?;
                    self.begin_vehicle()?;
                    self.vehicle.vehicle = idx;
                    if let Err(err) = self.vehicle_key('e') {
                        if self.mode == Mode::Vehicle {
                            self.cancel();
                        }
                        return Err(err);
                    }
                    if self.theft.is_some() {
                        return Ok(());
                    }
                }
                if self
                    .mission
                    .world
                    .boarded_vehicle()
                    .is_some_and(|b| b.id == id && !self.mission.world.passenger_only())
                {
                    let idx = nearby_index(&self.mission.world, id).context("no vehicle nearby")?;
                    self.begin_vehicle()?;
                    self.vehicle.vehicle = idx;
                    self.vehicle_key('0')?;
                }
                Ok(())
            }
            'e' | 'h' | 'l' | 'f' => {
                let console_key = match key {
                    'e' => 'e',
                    'h' => '5',
                    'l' => 'l',
                    _ => VehicleInput::Fold.key(),
                };
                let idx = nearby_index(world, id).context("no vehicle nearby")?;
                self.begin_vehicle()?;
                self.vehicle.vehicle = idx;
                if let Err(err) = self.vehicle_key(console_key) {
                    if self.mode == Mode::Vehicle {
                        self.cancel();
                    }
                    return Err(err);
                }
                if self.mode == Mode::Vehicle {
                    self.cancel();
                }
                Ok(())
            }
            'c' => {
                let row_id = device_id(v, &CRUISE, None);
                self.begin(DEVICE_LIST.id, row_id, Deed::Act('c'))?;
                self.cancel();
                Ok(())
            }
            '1' => {
                let row_id = device_id(v, &CRUISE_SPEED, None);
                self.open_panel(DEVICE_LIST.id)?;
                self.begin(DEVICE_LIST.id, row_id, Deed::Act('.'))
            }
            'K' => self.track_vehicle(id),
            'b' => {
                let row_id = device_id(v, &BRAKE_HOLD, None);
                self.begin(DEVICE_LIST.id, row_id, Deed::Act('.'))?;
                self.cancel();
                Ok(())
            }
            'a' => {
                let row_id = u64::from(id) << 32;
                self.begin(handling::PANEL.id, row_id, Deed::Act('.'))
            }
            'd' => self.open_panel(DEVICE_LIST.id),
            'y' => {
                self.open_panel(DEVICE_LIST.id)?;
                if self.mission.world.engine_toggle_enabled()
                    && !self.mission.world.vehicle_engines(id).is_empty()
                {
                    if let Some(v) = self.mission.world.vehicle(id) {
                        self.panel.row = Some(device_id(v, &super::engines::ENGINES, Some(0)));
                    }
                }
                Ok(())
            }
            't' => self.open_panel(turrets::PANEL.id),
            'v' => {
                let at = anchor.context("vehicle out of reach")?;
                self.open_panel_with_return(INSPECTION.id, None)?;
                self.panel.pages.push(Page {
                    key: Key::Vehicle(id, at).id(),
                    row: 0,
                });
                Ok(())
            }
            'm' => {
                let idx = nearby_index(world, id).context("no vehicle nearby")?;
                self.begin_vehicle()?;
                self.vehicle.vehicle = idx;
                Ok(())
            }
            _ => bail!("choose a vehicle control"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{checkout, Table},
            Command, Input,
        },
        controls::panels::tests::{frames, reload, replayed},
        mission::Start,
        view::panels,
    };
    use crt_core::{vehicles::VehicleAction, MapSpec, Survivor, Wave};
    use serde_json::json;

    fn drive_chapter() -> (Session<'static>, u32) {
        let (data, maps) = checkout();
        let chapter = crate::mission::tutorial::Chapter::find("drive").unwrap();
        let mut session = chapter.session(data, maps, Default::default()).unwrap();
        let id = session.mission.world.vehicles().next().unwrap().id;
        let seat = {
            let world = &session.mission.world;
            let v = world.vehicle(id).unwrap();
            v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .find(|&p| controls_at(world, v, p))
                .expect("drive car must have working controls")
        };
        walk_to(&mut session, seat);
        (session, id)
    }

    fn walk_to(session: &mut Session<'static>, target: Point) {
        for _ in 0..8 {
            let here = session.mission.world.player();
            if here == target {
                break;
            }
            let key = if target.y > here.y {
                's'
            } else if target.y < here.y {
                'w'
            } else if target.x > here.x {
                'd'
            } else {
                'a'
            };
            session.key(key).unwrap();
        }
        assert_eq!(session.mission.world.player(), target);
    }

    fn scenario_lot(vehicle: &str, on_seat: bool) -> (Session<'static>, u32) {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut initial = start.build(data, Some(maps)).unwrap();
        // Mark as a scenario world matching web and tutorial sessions.
        let spec: MapSpec = serde_json::from_value(
            json!({"rows": vec![".".repeat(40); 40], "fill_ter": "t_pavement"}),
        )
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 7 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world
            .enable_vehicles(data.vehicle_catalog().unwrap(), initial.calendar().unwrap())
            .unwrap();
        let id = world
            .spawn_vehicle(vehicle, Point { x: 10, y: 10 }, Direction::East, 100)
            .unwrap();
        let seat = {
            let v = world.vehicle(id).unwrap();
            v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .find(|&p| controls_at(&world, v, p))
                .expect("vehicle must have working controls")
        };
        initial.world = world;
        initial.campaign.as_mut().unwrap().scenario_world = true;
        let mut session = Session::new(initial);
        if on_seat {
            walk_to(&mut session, seat);
        } else {
            let target = Direction::ALL
                .into_iter()
                .filter_map(|d| seat.neighbor(d))
                .find(|&p| {
                    session.mission.world.vehicle_at(p).is_none()
                        && !session.mission.world.vehicle_wall(p, seat)
                })
                .expect("open square beside controls");
            walk_to(&mut session, target);
        }
        (session, id)
    }

    /// The tutorial car shows both speeds before it moves. Two forward presses
    /// set 12 km/h for free, then two turns reach it after a save or replay.
    #[test]
    fn cruise_pedals_set_the_target_before_the_car_moves() {
        let (mut game, id) = drive_chapter();
        let mut table = Table::new(&game);
        table.done(
            Command::Action {
                id: "control_vehicle".into(),
            },
            &mut game,
        );
        let speeds = |game: &Session| {
            let hud = crate::view::snapshot::Snapshot::for_web(
                game,
                crate::client::status::Status::default(),
                Language::En,
            )
            .hud
            .vehicle_hud
            .unwrap();
            (hud.speed, hud.cruise)
        };
        let start = game.mission.world.elapsed_moves();
        let origin = game.mission.world.vehicle(id).unwrap().origin;
        assert_eq!(speeds(&game), (0, Some(0)));
        for target in [1, 2] {
            table.press(Input::Up, &mut game);
            assert_eq!(speeds(&game), (0, Some(target)));
            assert_eq!(game.mission.world.elapsed_moves(), start);
            assert_eq!(game.mission.world.vehicle(id).unwrap().origin, origin);
        }
        assert_eq!(speeds(&reload(&game)), (0, Some(2)));
        assert_eq!(speeds(&replayed(&game)), (0, Some(2)));
        for (speed, offset) in [(1, 1), (2, 3)] {
            table.press(Input::Char('.'), &mut game);
            assert_eq!(speeds(&game), (speed, Some(2)));
            assert_eq!(
                game.mission.world.vehicle(id).unwrap().origin.x,
                origin.x + offset
            );
        }
        table.press(Input::Down, &mut game);
        assert_eq!(speeds(&game), (2, Some(1)));
        table.press(Input::Char('.'), &mut game);
        assert_eq!(speeds(&game), (1, Some(1)));
        table.press(Input::Char('X'), &mut game);
        assert_eq!(speeds(&game), (0, Some(0)));
        assert_eq!(speeds(&reload(&game)), (0, Some(0)));
        assert_eq!(speeds(&replayed(&game)), (0, Some(0)));
    }

    /// Remember the tutorial car via the driving popup. Reload and replay
    /// the physical choice, then forget it without moving the car or the clock.
    #[test]
    fn tracking_in_controls_survives_a_checkpoint_and_replay() {
        let (mut game, id) = drive_chapter();
        let mut table = Table::new(&game);
        let controls = Command::Action {
            id: "control_vehicle".into(),
        };
        table.done(controls.clone(), &mut game);
        let before = game.mission.world.elapsed_moves();
        table.done(controls.clone(), &mut game);
        table.press(Input::Char('k'), &mut game);
        assert_eq!(game.mission.world.vehicle_tracking(id), Some(false));
        table.press(Input::Char('K'), &mut game);
        assert_eq!(game.mode, Mode::Move);
        for mut copy in [reload(&game), replayed(&game)] {
            assert_eq!(copy.mission.world.vehicle_tracking(id), Some(true));
            let mut table = Table::new(&copy);
            table.press(Input::Char('m'), &mut copy);
            let web = crate::view::snapshot::Snapshot::for_web(
                &copy,
                crate::client::status::Status::default(),
                Language::En,
            );
            let vehicles = web.map_notes.unwrap().vehicles;
            assert_eq!(
                vehicles.at.into_iter().collect::<Vec<_>>(),
                [copy.overmap_player()]
            );
            assert_eq!(vehicles.names, ["Car"]);
            for (i, frame) in frames(&copy).iter().enumerate() {
                let name = if i < 2 { "자동차" } else { "Car" };
                assert!(frame.contains(name), "{frame}");
            }
            table.press(Input::Esc, &mut copy);
            table.done(controls.clone(), &mut copy);
            table.press(Input::Char('K'), &mut copy);
            assert_eq!(copy.mission.world.elapsed_moves(), before);
            assert_eq!(
                reload(&copy).mission.world.vehicle_tracking(id),
                Some(false)
            );
            assert_eq!(
                replayed(&copy).mission.world.vehicle_tracking(id),
                Some(false)
            );
        }
    }

    /// Switching off a queued target must cancel motion. Toggle the tutorial
    /// car via the real popup, reload, and compare immediate pedal response.
    #[test]
    fn disabling_cruise_survives_reload_and_replay() {
        let (mut game, id) = drive_chapter();
        let mut table = Table::new(&game);
        let controls = Command::Action {
            id: "control_vehicle".into(),
        };
        table.done(controls.clone(), &mut game);
        table.press(Input::Up, &mut game);
        table.press(Input::Up, &mut game);
        table.done(controls.clone(), &mut game);
        table.press(Input::Char('c'), &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.vehicle_cruise(id), None);
        assert_eq!(reload(&game).mission.world.vehicle_cruise(id), None);
        assert_eq!(replayed(&game).mission.world.vehicle_cruise(id), None);
        let start = game.mission.world.elapsed_moves();
        table.press(Input::Up, &mut game);
        assert_eq!(game.mission.world.vehicle(id).unwrap().speed, 1);
        assert!(game.mission.world.elapsed_moves() > start);
        table.done(controls, &mut game);
        table.press(Input::Char('c'), &mut game);
        assert_eq!(game.mission.world.vehicle_cruise(id), Some(2));
        assert_eq!(replayed(&game).mission.world.vehicle_cruise(id), Some(2));
    }

    /// What: pressing BN's smash key (`'s'` -> `'X'`) while driving pulls the
    /// handbrake (#391), and `Notice::Kept` warnings appear in web `screen.notice`
    /// while `Mode::Panel` or `Mode::Vehicle` is open (#395). Why: BN routes
    /// `ACTION_SMASH` to `handbrake()` while driving, and `snapshot.rs` dropped
    /// `Said` refusals outside `Mode::Move`. How: board & accelerate the
    /// Tutorial Ch 8 car, send `Input::Char('X')`, check brake speed drop, then
    /// open `CONTROLS` (`Mode::Panel`) and `Mode::Vehicle` and check snapshots.
    #[test]
    fn smash_key_pulls_handbrake_and_panel_snapshots_keep_warn_notices() {
        let (mut game, id) = drive_chapter();
        let mut table = Table::new(&game);
        table.done(
            Command::Action {
                id: "control_vehicle".into(),
            },
            &mut game,
        );
        table.press(Input::Char('w'), &mut game);
        table.press(Input::Char('.'), &mut game);
        let moving = game.mission.world.vehicle(id).unwrap().speed;
        assert!(moving > 0, "expected car to accelerate");
        table.press(Input::Char('X'), &mut game);
        assert!(
            game.mission.world.vehicle(id).unwrap().speed < moving,
            "expected X (BN s) to pull handbrake"
        );

        table.done(
            Command::Action {
                id: "control_vehicle".into(),
            },
            &mut game,
        );
        assert_eq!(game.mode, Mode::Panel);
        let warn = crate::controls::Notice::Kept(Message::new(
            crate::view::marks::Tone::Warn,
            "경고 테스트",
            "Warn test",
        ));
        game.notice = Some(warn.clone());
        game.refused = Some(None);
        for (lang, expected) in [(Language::Ko, "경고 테스트"), (Language::En, "Warn test")] {
            let snap = crate::view::snapshot::Snapshot::for_web(
                &game,
                crate::client::status::Status::default(),
                lang,
            );
            let notice = snap
                .screen
                .notice
                .as_ref()
                .map(|line| crate::view::screen::plain(line));
            assert_eq!(notice.as_deref(), Some(expected));
        }

        game.mode = Mode::Vehicle;
        game.notice = Some(warn);
        game.refused = Some(None);
        let snap = crate::view::snapshot::Snapshot::for_web(
            &game,
            crate::client::status::Status::default(),
            Language::En,
        );
        let notice = snap
            .screen
            .notice
            .as_ref()
            .map(|line| crate::view::screen::plain(line));
        assert_eq!(notice.as_deref(), Some("Warn test"));
    }

    /// What: pressing `^` (`control_vehicle`) on a car seat takes the wheel
    /// and starts the engine in one command on the live map, recording `$b$e`
    /// canonically for replay; pressing `^` again opens `vehicle-controls`.
    /// Why: CBN-parity 1-key drive UX and concise popup over the live map.
    /// How: use real Tutorial Ch 8 `drive` scenario car, walk onto its seat,
    /// invoke `Command::Action { id: "control_vehicle" }` twice, check state,
    /// popup rows, both languages/sizes, reload, replay, `[d]` Devices, `[s]`.
    #[test]
    fn control_vehicle_boards_and_starts_then_opens_popup() {
        let (mut game, id) = drive_chapter();
        let mut table = Table::new(&game);
        table.done(
            Command::Action {
                id: "control_vehicle".into(),
            },
            &mut game,
        );
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.boarded_vehicle().map(|v| v.id), Some(id));
        assert!(
            game.mission
                .world
                .lead_deck(game.mission.world.vehicle(id).unwrap())
                .engine_on
        );
        assert!(game.commands().contains("$b") && game.commands().contains("$e"));
        assert!(replayed(&game)
            .mission
            .world
            .boarded_vehicle()
            .is_some_and(|v| v.id == id && v.engine_on));

        table.done(
            Command::Action {
                id: "control_vehicle".into(),
            },
            &mut game,
        );
        assert_eq!(game.mode, Mode::Panel);
        assert_eq!(game.panel.id, CONTROLS.id);
        let en = panels::current(&game, Language::En).unwrap();
        let keys: Vec<_> = en.rows.iter().filter_map(|r| r.shortcut).collect();
        for want in ['q', 's', 'e', 'l', 'c', 'a', 'd', 'v', 'm'] {
            assert!(keys.contains(&want), "missing {want} in {keys:?}");
        }
        for frame in frames(&game) {
            assert!(
                frame.contains("차량 조종 장치") || frame.contains("Vehicle Controls"),
                "{frame}"
            );
        }
        let reloaded = reload(&game);
        assert_eq!(reloaded.panel.id, CONTROLS.id);

        // `[d]` opens the electronics & devices list (#261).
        table.press(Input::Char('d'), &mut game);
        assert_eq!(game.mode, Mode::Panel);
        assert_eq!(game.panel.id, DEVICE_LIST.id);
        table.press(Input::Esc, &mut game);
        table.done(
            Command::Action {
                id: "control_vehicle".into(),
            },
            &mut game,
        );

        // `s` stops the engine and releases controls so player can walk off.
        table.press(Input::Char('s'), &mut game);
        assert_eq!(game.mode, Mode::Move);
        let v = game.mission.world.vehicle(id).unwrap();
        assert!(!v.engine_on);
        assert!(
            game.mission.world.boarded_vehicle().is_none() || game.mission.world.passenger_only()
        );
    }

    /// What: pressing `^` while standing beside (not on) a vehicle's working
    /// controls opens the concise `vehicle-controls` popup without boarding,
    /// and `q` closes the popup without quitting the game.
    /// Why: players standing adjacent to external controls need quick access
    /// to devices/examine/cargo without triggering exit.
    /// How: walk beside a parked `bicycle` (open-air controls), trigger
    /// `control_vehicle`, assert popup opens without boarding and `q` exits.
    #[test]
    fn control_vehicle_beside_controls_opens_popup_and_q_closes() {
        let (mut game, _) = scenario_lot("bicycle", false);
        game.scenario_action("control_vehicle").unwrap();
        assert_eq!(game.mode, Mode::Panel);
        assert_eq!(game.panel.id, CONTROLS.id);
        assert!(game.mission.world.boarded_vehicle().is_none());
        let en = panels::current(&game, Language::En).unwrap();
        assert!(!en.rows.iter().any(|r| r.shortcut == Some('q')));
        assert!(en.rows.iter().any(|r| r.shortcut == Some('v')));
        assert!(en.rows.iter().any(|r| r.shortcut == Some('m')));
        let cmd = crate::client::keys::translate(Input::Char('q'), &game).unwrap();
        assert_eq!(cmd, Command::Back {});
        game.cancel();
        assert_eq!(game.mode, Mode::Move);
    }

    /// What: a bicycle (`MUSCLE_LEGS`) takes the wheel cleanly via `^` without
    /// failing `start_engine` and without claiming a motor engine started;
    /// pressing `w` sets the target for the next turn on the live map.
    /// Why: engine-less/muscle vehicles must stay seamless under 1-key `^`.
    /// How: spawn a `bicycle`, place survivor on its saddle, trigger
    /// `control_vehicle`, verify KO/EN feedback and drive with `w.`.
    #[test]
    fn control_vehicle_boards_bicycle_without_motor_message() {
        let (mut game, id) = scenario_lot("bicycle", true);
        game.scenario_action("control_vehicle").unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.boarded_vehicle().map(|v| v.id), Some(id));
        let ko = crate::view::View {
            language: Language::Ko,
            color: false,
        }
        .frame(&game, 80, 24);
        assert!(!ko.contains("시동을 걸고"), "{ko}");
        game.key('w').unwrap();
        assert_eq!(game.mission.world.vehicle_cruise(id), Some(1));
        game.key('.').unwrap();
        assert!(game.mission.world.vehicle(id).unwrap().speed > 0);
    }

    /// What: diagonal keys `7`, `9`, `1`, `3` in `Mode::Move` while driving
    /// execute steer+throttle in one turn (`$7`/`$9`/`$1`/`$3`), and replay
    /// reproduces the exact vehicle heading and position.
    /// Why: live-map 8-way driving with diagonals matching CBN.
    /// How: board & start a `car` on pavement, send `9` (NE: steer +1,
    /// throttle +1), verify speed/origin/heading and replay parity.
    #[test]
    fn diagonal_driving_keys_steer_and_throttle_on_map() {
        let (mut game, id) = scenario_lot("car", true);
        game.scenario_action("control_vehicle").unwrap();
        let before = game.mission.world.vehicle(id).unwrap().clone();
        game.key('9').unwrap();
        let after = game.mission.world.vehicle(id).unwrap().clone();
        assert!(after.speed > before.speed);
        assert!(game.commands().contains("$9"), "{}", game.commands());
        let again = replayed(&game);
        assert_eq!(
            again.mission.world.vehicle(id).unwrap().origin,
            after.origin
        );
        assert_eq!(
            again.mission.world.vehicle(id).unwrap().facing,
            after.facing
        );
        assert_eq!(again.mission.world.vehicle(id).unwrap().speed, after.speed);
    }

    /// What: the `vehicle-controls` popup phrases engine, headlights, and
    /// cruise control actions cleanly without trailing raw `on`/`off` states.
    /// Why: #286 caught awkward `[e] Turn off engine on`, `[l] Toggle headlights
    /// off`, and `[c] Cycle cruise control off` labels in both EN and KO.
    /// How: board & start a `car`, open `CONTROLS`, and inspect `[e]`/`[l]`/`[c]`.
    #[test]
    fn vehicle_controls_popup_labels_engine_lights_and_cruise_cleanly() {
        let (mut game, _) = scenario_lot("car", true);
        game.scenario_action("control_vehicle").unwrap();
        game.scenario_action("control_vehicle").unwrap();
        let en = panels::current(&game, Language::En).unwrap();
        let label = |panel: &panels::ListPanel, key| {
            panel
                .rows
                .iter()
                .find(|r| r.shortcut == Some(key))
                .expect("row")
                .cells
                .join(" ")
        };
        assert_eq!(label(&en, 'e').trim(), "[e] Turn off the engine");
        assert_eq!(label(&en, 'l').trim(), "[l] Turn on headlights");
        assert_eq!(label(&en, 'c').trim(), "[c] Disable cruise control +0 km/h");
        let ko = panels::current(&game, Language::Ko).unwrap();
        assert_eq!(label(&ko, 'e').trim(), "[e] 시동 끄기");
        assert_eq!(label(&ko, 'l').trim(), "[l] 전조등 켜기");
        assert_eq!(label(&ko, 'c').trim(), "[c] 순항 제어 끄기 +0 km/h");
    }

    /// What: a hitched `covered_wagon` (`yoke_harness`, `power: 0`,
    /// `fuel_type: "animal"`) is recognized by `engine_kinds`, started via
    /// 1-key `^` without motor-engine text, driven immediately with `w`, and
    /// shows `[e]` engine toggle inside `vehicle-controls`; an unhitched wagon
    /// stays `(false, false)`.
    /// Why: `#333` — `engine_kinds` required `def.power > 0`, leaving hitched
    /// animal wagons unstartable and undriveable via `^` on `0.237.0`+.
    /// How: import a tame `mon_horse` via a temp BN save (cleaned up at once),
    /// spawn `covered_wagon`, test unhitched vs hitched `engine_kinds`, harness
    /// the horse, invoke `control_vehicle`, drive with `w`, and open `CONTROLS`.
    #[test]
    fn control_vehicle_starts_hitched_covered_wagon_without_motor_message() {
        use crt_core::vehicles::FittingKind::Harness;
        use std::{
            fs,
            sync::atomic::{AtomicUsize, Ordering},
        };
        static N: AtomicUsize = AtomicUsize::new(0);
        let (data, maps) = checkout();
        let dir = std::env::temp_dir().join(format!(
            "crt-wagon-ctrl-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
        let pet = json!({"12":{"bp":"num_bp","eff_type":"pet","duration":1,"intensity":1}});
        let player = json!({"turn":43200,"player":{
            "name":"Kai","abs_pos":[5,5,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
            "skills":{"mechanics":4,"electronics":4},"stamina":8000,
            "worn":[{"typeid":"backpack"}]},
            "active_monsters":[{"typeid":"mon_horse","pos_abs":[6,5,0],"hp":41,"friendly":-1,
                "effects":{"pet":pet}}]});
        let path = dir.join("test.sav");
        fs::write(&path, format!("# version 30\n{player}")).unwrap();
        let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_dirt",144]]}]);
        fs::write(dir.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
        let save = crt_core::BnSave::load_world(&path, data);
        fs::remove_dir_all(dir).unwrap();
        let mut mission = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save.unwrap()),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        mission.campaign.as_mut().unwrap().scenario_world = true;
        let player_pos = mission.world.player();
        let horse_slot = mission.world.monsters()[0].spawn_index();
        let (id, yoke, at) = (-5i32..=5)
            .flat_map(|dx| (-5i32..=5).map(move |dy| (dx, dy)))
            .find_map(|(dx, dy)| {
                let at = Point {
                    x: (i32::from(player_pos.x) + dx).max(0) as u16,
                    y: (i32::from(player_pos.y) + dy).max(0) as u16,
                };
                let mut next = mission.clone();
                let id = next
                    .world
                    .spawn_vehicle("covered_wagon", at, Direction::East, 0)
                    .ok()?;
                let yoke = next
                    .world
                    .vehicle_fittings(id)
                    .into_iter()
                    .find(|f| {
                        f.kind == Harness
                            && next
                                .world
                                .clone()
                                .harness_animal(id, f.part, horse_slot)
                                .is_ok()
                    })?
                    .part;
                Some((id, yoke, at))
            })
            .expect("open dirt spot beside tame horse");
        let id2 = mission
            .world
            .spawn_vehicle("covered_wagon", at, Direction::East, 0)
            .unwrap();
        assert_eq!(id, id2);
        let unhitched = mission.world.vehicle(id).unwrap();
        assert_eq!(engine_kinds(&mission.world, unhitched), (false, false));

        mission
            .world
            .harness_animal(id, yoke, horse_slot)
            .expect("harness horse");
        let seat = {
            let v = mission.world.vehicle(id).unwrap();
            v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .find(|&p| controls_at(&mission.world, v, p))
                .expect("reins seat")
        };
        assert_eq!(
            engine_kinds(&mission.world, mission.world.vehicle(id).unwrap()),
            (true, false)
        );
        let mut game = Session::new(mission);
        walk_to(&mut game, seat);
        game.scenario_action("control_vehicle").unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.boarded_vehicle().map(|v| v.id), Some(id));
        assert!(game.mission.world.vehicle(id).unwrap().engine_on);
        let ko = crate::view::View {
            language: Language::Ko,
            color: false,
        }
        .frame(&game, 80, 24);
        assert!(!ko.contains("시동을 걸고"), "{ko}");
        game.mission
            .world
            .vehicle_action(
                id,
                crt_core::vehicles::VehicleAction::Drive {
                    steer: 0,
                    throttle: 1,
                },
            )
            .unwrap();
        assert!(game.mission.world.vehicle(id).unwrap().speed > 0);
        game.scenario_action("control_vehicle").unwrap();
        let en = panels::current(&game, Language::En).unwrap();
        let row = en
            .rows
            .iter()
            .find(|r| r.shortcut == Some('e'))
            .expect("[e] toggle row");
        assert_eq!(row.cells.join(" ").trim(), "[e] Turn off the engine");
    }

    /// Vehicle controls rows display km/h matching the HUD instead of raw
    /// tiles-per-turn integers (`#394`).
    /// Setup: start a `bicycle`, accelerate to speed `1`, enable cruise at `1`,
    /// and verify `[s]`, `[h]`, and `[c]` show `6 km/h` / `+6 km/h` in EN and KO.
    #[test]
    fn control_vehicle_rows_display_kmh_not_raw_speed_step() {
        assert_eq!(speed_kmh(0), 0);
        assert_eq!(speed_kmh(1), 6);
        assert_eq!(speed_kmh(-2), -12);
        let (mut game, id) = scenario_lot("bicycle", true);
        game.scenario_action("control_vehicle").unwrap();
        game.mission
            .world
            .vehicle_action(
                id,
                crt_core::vehicles::VehicleAction::Drive {
                    steer: 0,
                    throttle: 1,
                },
            )
            .unwrap();
        game.mission.world.set_vehicle_cruise(id, Some(1)).unwrap();
        assert_eq!(game.mission.world.vehicle(id).unwrap().speed, 1);
        game.scenario_action("control_vehicle").unwrap();
        let en = panels::current(&game, Language::En).unwrap();
        let cell = |k| {
            en.rows
                .iter()
                .find(|r| r.shortcut == Some(k))
                .unwrap()
                .cells[2]
                .clone()
        };
        assert_eq!(cell('s'), "6 km/h");
        assert_eq!(cell('h'), "6 km/h");
        assert_eq!(cell('c'), "+6 km/h");
        let ko = panels::current(&game, Language::Ko).unwrap();
        assert_eq!(
            ko.rows
                .iter()
                .find(|r| r.shortcut == Some('h'))
                .unwrap()
                .cells[2],
            "6 km/h"
        );
    }

    /// What: a pedal-only `bicycle` omits `0/0 kJ` and uses pedaling wording
    /// instead of engine wording when idle, active, or refusing exit (`#513`).
    /// Why: `MUSCLE_LEGS` bicycles have no engine, battery, or fuel tank, yet
    /// displayed `시동 켬`, `0/0 kJ`, and `시동을 끄기 전에는 내릴 수 없습니다.`.
    /// How: open `scenario_lot("bicycle", false)` and `scenario_lot("car", false)`,
    /// assert `vehicle_is_pedal_only`, inspect `$` frames idle, pedaling, and
    /// after refusing exit (`b`) in both KO and EN.
    #[test]
    fn pedal_only_bicycle_uses_pedaling_copy_and_omits_zero_kj() {
        let (mut game, bike) = scenario_lot("bicycle", true);
        let (car_game, car) = scenario_lot("car", true);
        assert!(game.mission.world.vehicle_is_pedal_only(bike));
        assert!(!car_game.mission.world.vehicle_is_pedal_only(car));

        game.key('$').unwrap();
        for (i, screen) in crate::controls::panels::tests::frames(&game)
            .iter()
            .enumerate()
        {
            let want = if i < 2 { "정지" } else { "Stopped" };
            assert!(screen.contains(want), "{screen}");
            assert!(!screen.contains("0/0 kJ"), "{screen}");
        }
        game.key('b').unwrap();
        game.key('$').unwrap();
        game.key('e').unwrap();
        for (i, screen) in crate::controls::panels::tests::frames(&game)
            .iter()
            .enumerate()
        {
            let want = if i < 2 {
                "페달 시작"
            } else {
                "Started pedaling"
            };
            assert!(screen.contains(want), "{screen}");
            assert!(!screen.contains("0 kJ"), "{screen}");
        }
        game.key('$').unwrap();
        for (i, screen) in crate::controls::panels::tests::frames(&game)
            .iter()
            .enumerate()
        {
            let want = if i < 2 {
                "페달 밟는 중"
            } else {
                "Pedaling"
            };
            assert!(screen.contains(want), "{screen}");
            assert!(!screen.contains("0/0 kJ"), "{screen}");
        }
        let err = game.key('b').unwrap_err();
        let said = &err
            .downcast_ref::<crate::controls::panels::Said>()
            .unwrap()
            .0;
        assert_eq!(said.text(Language::Ko), "내리기 전에 먼저 페달을 멈추세요.");
        assert_eq!(said.text(Language::En), "Stop pedaling before leaving.");
    }

    /// What: an airborne aircraft hides `[a] Auto-drive to square` in the `^`
    /// vehicle-controls menu while keeping flight/engine/cruise actions. Why:
    /// `autodrive` is ground pathfinding and should not be offered aloft
    /// (`case171b`). How: board and start `SmallFlier1`, climb with `$<`,
    /// verify `flight_report().flying`, open `^`, and assert `a` is absent.
    #[test]
    fn flying_aircraft_omits_autodrive_from_vehicle_controls() {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut initial = start.build(data, Some(maps)).unwrap();
        let rows = vec![".".repeat(60); 60];
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": rows, "fill_ter": "t_pavement"})).unwrap();
        let at = Point { x: 20, y: 20 };
        let beside =
            (at.y - 4..at.y + 5).flat_map(|y| (at.x - 4..at.x + 5).map(move |x| Point { x, y }));
        let (world, id) = beside
            .into_iter()
            .find_map(|player| {
                let mut world = World::new(spec.build(data).unwrap(), player).ok()?;
                world.enable_wave(Wave::CURRENT).unwrap();
                world.set_survivor(Survivor::new(data)).unwrap();
                world.enable_injuries().unwrap();
                world.enable_combat().unwrap();
                world.enable_ranged().unwrap();
                let clock = initial.calendar().unwrap();
                world.enable_senses(clock).unwrap();
                world.enable_settlement(clock).unwrap();
                world
                    .enable_vehicles(data.vehicle_catalog().unwrap(), clock)
                    .unwrap();
                let id = world
                    .spawn_vehicle("SmallFlier1", at, Direction::North, 100)
                    .ok()?;
                world.vehicle_action(id, VehicleAction::Board).ok()?;
                world.vehicle_action(id, VehicleAction::Start).unwrap();
                Some((world, id))
            })
            .unwrap();
        initial.world = world;
        initial.campaign.as_mut().unwrap().scenario_world = true;
        let mut game = Session::new(initial);
        assert_eq!(game.mission.world.vehicle_cruise(id), None);
        game.replay("$<").unwrap();
        assert!(game
            .mission
            .world
            .flight_report(id)
            .is_some_and(|f| f.flying));
        game.scenario_action("control_vehicle").unwrap();
        let panel = panels::current(&game, Language::En).unwrap();
        let shortcuts: Vec<char> = panel.rows.iter().filter_map(|r| r.shortcut).collect();
        assert!(!shortcuts.contains(&'a'), "{shortcuts:?}");
        assert!(shortcuts.contains(&'q'), "{shortcuts:?}");
        assert!(shortcuts.contains(&'e'), "{shortcuts:?}");
        assert!(shortcuts.contains(&'c'), "{shortcuts:?}");
    }

    /// What: `^` exposes `[1]` Adjust vehicle autodrive speed and `[b]` Brake
    /// hold on a stationary car, and toggling `b` flips brake hold state and
    /// label (`#247`). Why: BN `vehicle_use.cpp:788-795` shows both while
    /// stopped. How: board a `car` via `scenario_lot`, open `^`, verify `[1]`
    /// and `[b]`, trigger `b`, reopen `^`, and verify `Brake hold: on`.
    #[test]
    fn controls_menu_exposes_autodrive_speed_and_brake_hold() {
        let (mut game, id) = scenario_lot("car", true);
        game.scenario_action("control_vehicle").unwrap();
        game.scenario_action("control_vehicle").unwrap();
        let panel = panels::current(&game, Language::En).unwrap();
        let label = |p: &panels::ListPanel, key| {
            p.rows
                .iter()
                .find(|r| r.shortcut == Some(key))
                .map(|r| r.cells.join(" "))
        };
        assert!(label(&panel, '1').is_some_and(|s| s.contains("Adjust vehicle autodrive speed")));
        assert!(label(&panel, 'b').is_some_and(|s| s.contains("Brake hold: off")));
        game.key('b').unwrap();
        assert!(game.mission.world.vehicle_brake_hold(id));
        game.scenario_action("control_vehicle").unwrap();
        let after = panels::current(&game, Language::En).unwrap();
        assert!(label(&after, 'b').is_some_and(|s| s.contains("Brake hold: on")));
    }

    fn light_row(game: &Session, lang: Language) -> Option<String> {
        panels::current(game, lang)?
            .rows
            .into_iter()
            .find(|r| r.shortcut == Some('l'))
            .map(|r| r.cells.join(" ").trim().to_owned())
    }

    fn scenario_lot_with_parts(
        vehicle: &str,
        extra_parts: &[serde_json::Value],
    ) -> (Session<'static>, u32) {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut initial = start.build(data, Some(maps)).unwrap();
        let clock = initial.calendar().unwrap();
        let spec: MapSpec = serde_json::from_value(
            json!({"rows": vec![".".repeat(40); 40], "fill_ter": "t_pavement"}),
        )
        .unwrap();
        let fresh = || {
            let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 7 }).unwrap();
            world.enable_wave(Wave::CURRENT).unwrap();
            world.set_survivor(Survivor::new(data)).unwrap();
            world.enable_injuries().unwrap();
            world.enable_combat().unwrap();
            world.enable_ranged().unwrap();
            world
                .enable_vehicles(data.vehicle_catalog().unwrap(), clock)
                .unwrap();
            world
        };
        let mut world = fresh();
        let id = world
            .spawn_vehicle(vehicle, Point { x: 10, y: 10 }, Direction::East, 0)
            .unwrap();
        if !extra_parts.is_empty() {
            let mut saved = serde_json::to_value(world.snapshot().unwrap()).unwrap();
            saved["vehicles"]["vehicles"][0]["parts"]
                .as_array_mut()
                .unwrap()
                .extend(extra_parts.iter().cloned());
            let mut restored = fresh();
            restored
                .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(fresh()))
                .unwrap();
            world = restored;
        }
        let seat = {
            let v = world.vehicle(id).unwrap();
            v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .find(|&p| controls_at(&world, v, p))
                .expect("vehicle must have working controls")
        };
        initial.world = world;
        initial.campaign.as_mut().unwrap().scenario_world = true;
        let mut session = Session::new(initial);
        walk_to(&mut session, seat);
        (session, id)
    }

    fn double_decker_lot(
        upstairs: bool,
        upper_parts: &[serde_json::Value],
    ) -> (Session<'static>, u32, u32) {
        use crt_core::overmap::{RegionCoord, Vertical};
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut initial = start.build(data, Some(maps)).unwrap();
        let clock = initial.calendar().unwrap();
        let spec: MapSpec = serde_json::from_value(
            json!({"rows": vec![".".repeat(50); 50], "fill_ter": "t_pavement"}),
        )
        .unwrap();
        let region = RegionCoord::new(1, 0).zone_id();
        let make_region = || World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
        let fresh = || {
            let mut world = make_region();
            world.enable_wave(Wave::CURRENT).unwrap();
            world.set_survivor(Survivor::new(data)).unwrap();
            world.enable_injuries().unwrap();
            world.enable_combat().unwrap();
            world.enable_ranged().unwrap();
            world.enable_settlement(clock).unwrap();
            world
                .enable_vehicles(data.vehicle_catalog().unwrap(), clock)
                .unwrap();
            world.enable_vehicle_cables().unwrap();
            world
        };
        let mut world = fresh();
        world.enter_zone(&region, Some(make_region())).unwrap();
        let lower_id = world
            .spawn_vehicle(
                "bus_double_decker",
                Point { x: 25, y: 25 },
                Direction::East,
                100,
            )
            .unwrap();
        let upper_id = world
            .decks(lower_id)
            .find(|d| d.is_upper_deck())
            .expect("bus_double_decker must have an upper deck")
            .id;
        let landing_offset = world
            .vehicle(upper_id)
            .unwrap()
            .parts
            .iter()
            .find(|p| p.part == "vehicle_stair_landing")
            .expect("upper deck stair landing")
            .offset;
        let upper_seat_offset = [landing_offset[0] + 1, landing_offset[1]];
        let start_pos = if upstairs {
            let lower = world.vehicle(lower_id).unwrap();
            let part = lower
                .parts
                .iter()
                .find(|p| p.part == "vehicle_stairs")
                .expect("lower deck stairs");
            lower.position(part.offset).unwrap()
        } else {
            let lower = world.vehicle(lower_id).unwrap();
            lower
                .parts
                .iter()
                .filter_map(|p| lower.position(p.offset))
                .find(|&p| controls_at(&world, lower, p))
                .expect("lower deck controls")
        };
        let mut saved = serde_json::to_value(world.snapshot().unwrap()).unwrap();
        if upstairs || !upper_parts.is_empty() {
            let upper_json = saved["vehicles"]["vehicles"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|v| v["id"] == upper_id)
                .expect("upper deck record");
            let parts = upper_json["parts"].as_array_mut().unwrap();
            if upstairs {
                parts.push(json!({
                    "part": "controls",
                    "offset": upper_seat_offset,
                    "hp": 100,
                    "charges": 0
                }));
            }
            parts.extend(upper_parts.iter().cloned());
        }
        saved["zones"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|z| z["id"] == region)
            .expect("bus zone")["player"] = json!({"x": start_pos.x, "y": start_pos.y});
        let mut restored = fresh();
        restored
            .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| {
                Ok(make_region())
            })
            .unwrap();
        world = restored;
        let target_seat = if upstairs {
            world.climb_vehicle(Vertical::Up, None, None).unwrap();
            world
                .vehicle(upper_id)
                .unwrap()
                .position(upper_seat_offset)
                .unwrap()
        } else {
            start_pos
        };
        initial.world = world;
        initial.campaign.as_mut().unwrap().scenario_world = true;
        let mut session = Session::new(initial);
        walk_to(&mut session, target_seat);
        (session, lower_id, upper_id)
    }

    /// What: `vehicle-controls` (`^`) on the upper deck (`z=1`) of a
    /// `bus_double_decker` offers `[l]` headlights, switches lamps mounted on
    /// `z=0`, and flips the label using `world.vehicle_shines()` (`#599`).
    /// Why: `bus_double_decker` places lights only on `z=0`, and previously
    /// `has_lights` / `controls_list` inspected only `v.parts` and `v.lights_on`.
    /// How: spawn `bus_double_decker`, mount `controls` beside the upper stair
    /// landing, climb to `z=1`, open `^`, toggle `l` on and off, and verify
    /// EN/KO labels, `vehicle_shines`, and replay parity.
    #[test]
    fn controls_menu_lights_work_from_upper_deck_of_bus_double_decker() {
        let (mut game, lower_id, upper_id) = double_decker_lot(true, &[]);
        let upper = game.mission.world.vehicle(upper_id).unwrap();
        assert!(has_lights(&game.mission.world, upper));

        game.scenario_action("control_vehicle").unwrap();
        game.scenario_action("control_vehicle").unwrap();
        assert_eq!(
            light_row(&game, Language::En).as_deref(),
            Some("[l] Turn on headlights")
        );
        assert_eq!(
            light_row(&game, Language::Ko).as_deref(),
            Some("[l] 전조등 켜기")
        );

        let mut table = Table::new(&game);
        table.press(Input::Char('l'), &mut game);
        assert!(game.mission.world.vehicle_shines(upper_id));
        assert!(game.mission.world.vehicle_shines(lower_id));
        assert!(!game.mission.world.vehicle(upper_id).unwrap().lights_on);
        assert!(game.mission.world.vehicle(lower_id).unwrap().lights_on);

        game.scenario_action("control_vehicle").unwrap();
        assert_eq!(
            light_row(&game, Language::En).as_deref(),
            Some("[l] Turn off headlights")
        );
        assert_eq!(
            light_row(&game, Language::Ko).as_deref(),
            Some("[l] 전조등 끄기")
        );

        let mut copy = replayed(&game);
        assert!(copy.mission.world.vehicle_shines(upper_id));
        copy.scenario_action("control_vehicle").unwrap();
        assert_eq!(
            light_row(&copy, Language::En).as_deref(),
            Some("[l] Turn off headlights")
        );

        table.press(Input::Char('l'), &mut game);
        assert!(!game.mission.world.vehicle_shines(upper_id));
        assert!(!game.mission.world.vehicle_shines(lower_id));
        game.scenario_action("control_vehicle").unwrap();
        assert_eq!(
            light_row(&game, Language::En).as_deref(),
            Some("[l] Turn on headlights")
        );
        assert_eq!(
            light_row(&game, Language::Ko).as_deref(),
            Some("[l] 전조등 켜기")
        );
    }

    /// What: `vehicle-controls` (`^`) shows `Turn off headlights` on a deck
    /// whose `lights_on` is `false` when another deck's lamp shines (`#599`).
    /// Why: checking `v.lights_on` instead of `world.vehicle_shines(v.id)`
    /// showed `Turn on headlights` while another deck's lamp was already lit.
    /// How: mount a lit `atomic_lamp` on `z=1` of `bus_double_decker`, open `^`
    /// from the `z=0` driver seat (`z0.lights_on == false`), verify `Turn off`
    /// in EN/KO, press `l`, and verify all decks go dark.
    #[test]
    fn controls_menu_label_reads_vehicle_shines_when_other_deck_is_lit() {
        let lit_atomic = json!({
            "part": "atomic_lamp",
            "offset": [0, 0],
            "hp": 20,
            "charges": 0,
            "systems": {"lit": "own"}
        });
        let (mut game, lower_id, upper_id) = double_decker_lot(false, &[lit_atomic]);
        assert!(!game.mission.world.vehicle(lower_id).unwrap().lights_on);
        assert!(game.mission.world.vehicle_shines(lower_id));
        assert!(game.mission.world.vehicle_shines(upper_id));

        game.scenario_action("control_vehicle").unwrap();
        game.scenario_action("control_vehicle").unwrap();
        assert_eq!(
            light_row(&game, Language::En).as_deref(),
            Some("[l] Turn off headlights")
        );
        assert_eq!(
            light_row(&game, Language::Ko).as_deref(),
            Some("[l] 전조등 끄기")
        );

        let mut table = Table::new(&game);
        table.press(Input::Char('l'), &mut game);
        assert!(!game.mission.world.vehicle_shines(lower_id));
        assert!(!game.mission.world.vehicle_shines(upper_id));
        game.scenario_action("control_vehicle").unwrap();
        assert_eq!(
            light_row(&game, Language::En).as_deref(),
            Some("[l] Turn on headlights")
        );
    }

    /// What: `vehicle-controls` (`^`) offers and toggles self-powered
    /// `ATOMIC_LIGHT` lamps (`atomic_lamp` and `atomic_light`, `epower == 0`)
    /// with accurate `vehicle_shines` labels, while refusing plain light-wheel
    /// mounts (`WHEEL_MOUNT_LIGHT` / `NEEDS_WHEEL_MOUNT_LIGHT`) and broken lamps
    /// (`#599`). Why: `has_lights` previously required `epower < 0` and the
    /// label checked `v.lights_on`, hiding atomic lamps and mislabelling them
    /// once lit. How: test plain `bicycle`, broken `atomic_lamp`, working
    /// `atomic_lamp` / `atomic_light`, and a same-deck dead-battery `headlight`
    /// plus `atomic_lamp` across toggle and replay.
    #[test]
    fn controls_menu_offers_and_toggles_atomic_lamps_without_matching_wheel_mounts() {
        {
            let (mut plain, id) = scenario_lot_with_parts("bicycle", &[]);
            assert!(!has_lights(
                &plain.mission.world,
                plain.mission.world.vehicle(id).unwrap()
            ));
            plain.scenario_action("control_vehicle").unwrap();
            plain.scenario_action("control_vehicle").unwrap();
            assert_eq!(light_row(&plain, Language::En), None);
        }
        {
            let broken = json!({"part": "atomic_lamp", "offset": [0, 0], "hp": 0, "charges": 0});
            let (mut game, id) = scenario_lot_with_parts("bicycle", &[broken]);
            assert!(!has_lights(
                &game.mission.world,
                game.mission.world.vehicle(id).unwrap()
            ));
            game.scenario_action("control_vehicle").unwrap();
            game.scenario_action("control_vehicle").unwrap();
            assert_eq!(light_row(&game, Language::En), None);
        }
        for lamp in ["atomic_lamp", "atomic_light"] {
            let part = json!({"part": lamp, "offset": [0, 0], "hp": 20, "charges": 0});
            let (mut game, id) = scenario_lot_with_parts("bicycle", &[part]);
            assert!(
                has_lights(&game.mission.world, game.mission.world.vehicle(id).unwrap()),
                "{lamp}"
            );
            game.scenario_action("control_vehicle").unwrap();
            game.scenario_action("control_vehicle").unwrap();
            assert_eq!(
                light_row(&game, Language::En).as_deref(),
                Some("[l] Turn on headlights"),
                "{lamp}"
            );
            assert_eq!(
                light_row(&game, Language::Ko).as_deref(),
                Some("[l] 전조등 켜기"),
                "{lamp}"
            );

            let mut table = Table::new(&game);
            table.press(Input::Char('l'), &mut game);
            assert!(game.mission.world.vehicle_shines(id), "{lamp}");
            assert!(!game.mission.world.vehicle(id).unwrap().lights_on, "{lamp}");

            game.scenario_action("control_vehicle").unwrap();
            assert_eq!(
                light_row(&game, Language::En).as_deref(),
                Some("[l] Turn off headlights"),
                "{lamp}"
            );
            assert_eq!(
                light_row(&game, Language::Ko).as_deref(),
                Some("[l] 전조등 끄기"),
                "{lamp}"
            );

            let mut copy = replayed(&game);
            assert!(copy.mission.world.vehicle_shines(id), "{lamp}");
            copy.scenario_action("control_vehicle").unwrap();
            assert_eq!(
                light_row(&copy, Language::En).as_deref(),
                Some("[l] Turn off headlights"),
                "{lamp}"
            );

            table.press(Input::Char('l'), &mut game);
            assert!(!game.mission.world.vehicle_shines(id), "{lamp}");
            game.scenario_action("control_vehicle").unwrap();
            assert_eq!(
                light_row(&game, Language::En).as_deref(),
                Some("[l] Turn on headlights"),
                "{lamp}"
            );
        }
        {
            let parts = [
                json!({"part": "headlight", "offset": [1, 0], "hp": 20, "charges": 0}),
                json!({"part": "atomic_lamp", "offset": [0, 0], "hp": 20, "charges": 0}),
            ];
            let (mut game, id) = scenario_lot_with_parts("bicycle", &parts);
            game.scenario_action("control_vehicle").unwrap();
            game.scenario_action("control_vehicle").unwrap();
            let mut table = Table::new(&game);
            table.press(Input::Char('l'), &mut game);
            assert!(game.mission.world.vehicle_shines(id));
            assert!(!game.mission.world.vehicle(id).unwrap().lights_on);
            game.scenario_action("control_vehicle").unwrap();
            assert_eq!(
                light_row(&game, Language::En).as_deref(),
                Some("[l] Turn off headlights")
            );
            assert_eq!(
                light_row(&game, Language::Ko).as_deref(),
                Some("[l] 전조등 끄기")
            );
            table.press(Input::Char('l'), &mut game);
            assert!(!game.mission.world.vehicle_shines(id));
        }
    }
}
