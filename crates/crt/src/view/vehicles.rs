//! Vehicle power values come from the same live cells used by the engine,
//! portable chargers and lights. Cargo and work rows show physical ids.

use super::{
    fit_name, seconds, valley::arrow, Language, Place, View, AMBER, DANGER, DIM, MINT, RUST, WATER,
};
use crate::controls::{devices, Session, VehicleInput, VehicleMenu};
use crate::mission::Mission;
use crt_core::{
    vehicles::{Cooling, Vehicle},
    World, MOVES_PER_TURN,
};

/// The words behind the name of a container with solids, for every level.
pub(super) fn nested_mark(lang: Language, world: &World, id: u64) -> String {
    let count = world.nested(id).count();
    if count == 0 {
        return String::new();
    }
    let (ko, en) = (format!(" 내용물 {count}개"), format!(" {count} items"));
    lang.text(&ko, &en).to_owned()
}

impl Language {
    fn vehicle_tab(self, input: VehicleInput) -> &'static str {
        use VehicleInput::*;
        match input {
            Drive => self.text("운전", "Drive"),
            Coolers => self.text("냉장·냉동", "Coolers"),
            Store => self.text("싣기", "Store"),
            Take => self.text("꺼내기", "Retrieve"),
            Charge => self.text("전지 충전", "Charge cell"),
            Discharge => self.text("차량 충전", "Discharge cell"),
            Cables => self.text("전력 케이블", "Power cables"),
            Refuel => self.text("주유", "Refuel"),
            Tanks => self.text("액체 탱크", "Liquid tanks"),
            Repair => self.text("수리", "Repair"),
            Remove => self.text("분리", "Remove"),
            Install => self.text("설치", "Install"),
            Build => self.text("새 차체", "New chassis"),
            Extend => self.text("차체 연장", "Extend chassis"),
            Fold => self.text("접기", "Fold"),
            Unfold => self.text("펼쳐놓기", "Unfold"),
        }
    }

    fn tank_status(self, world: &World, v: &Vehicle, index: usize) -> String {
        let part = &v.parts[index];
        let kind = if part.hp == 0 {
            self.text("고장", "broken")
        } else if part.charges == 0 {
            self.text("비어있음", "empty")
        } else {
            part.fuel
                .as_deref()
                .map_or("?", |id| self.item_name_by_id(world.map().catalog(), id))
        };
        let mut status = format!(
            "{} #{}  {kind} ×{}   {}°C",
            self.text("탱크", "Tank"),
            index + 1,
            part.charges,
            world
                .tank_temperature(v.id, index)
                .expect("listed tank")
                .temperature_c
        );
        if let Some(liquid) = part.liquid {
            status.push_str(&format!(
                "   {} {}",
                self.text("독", "Poison"),
                liquid.poison
            ));
        }
        status
    }

    /// The endings for blood and for a label on a part or a mount.
    pub(super) fn part_notes(self, blood: u32, label: Option<&str>) -> String {
        let mut notes = String::new();
        if blood > 0 {
            notes.push_str(self.text("  피 묻음", "  bloodstained"));
        }
        if let Some(label) = label {
            notes.push_str(&format!("  {}: {label}", self.text("라벨", "label")));
        }
        notes
    }

    /// The watts of each generator, as BN's vehicle screen shows them.
    fn power_sources(self, world: &World, id: u32) -> Option<String> {
        let now = world.vehicle_power_sources(id)?;
        let parts = [
            (self.text("태양", "Solar"), now.solar),
            (self.text("풍력", "Wind"), now.wind),
            (self.text("수차", "Water"), now.water_wheel),
            (self.text("반응로", "Reactor"), now.reactor),
        ]
        .into_iter()
        .filter_map(|(name, watts)| Some(format!("{name} {}W", watts?)))
        .collect::<Vec<_>>();
        // No heading: all four with their watts must fit in 56 columns.
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    fn vehicle_state(self, world: &World, v: &Vehicle) -> String {
        let tr = |ko, en| self.text(ko, en);
        let lead = world.lead_deck(v);
        let pedal_only = world.vehicle_is_pedal_only(v.id);
        let engine = if lead.locked() {
            tr("잠김", "Locked")
        } else if lead.alarm() {
            tr("경보", "ALARM")
        } else if lead.engine_on && pedal_only {
            tr("페달 밟는 중", "Pedaling")
        } else if lead.engine_on {
            tr("시동 켬", "Engine on")
        } else if pedal_only {
            tr("정지", "Stopped")
        } else {
            tr("시동 끔", "Engine off")
        };
        let lights = if world.vehicle_shines(v.id) {
            tr("조명 켬", "Lit")
        } else {
            tr("조명 끔", "Dark")
        };
        let craft = world.flight_report(v.id);
        // Skids, floats and a machine in the air need no wheels. A narrow
        // screen cuts the end of the line, so the instruments come first.
        let first = if let Some(craft) = craft {
            let share = u64::from(craft.lift) * 100 / u64::from(craft.weight.max(1));
            let (altitude, lift) = (tr("고도", "Altitude"), tr("양력", "Lift"));
            format!("{altitude} {} {lift} {share}%   ", craft.altitude)
        } else if world.vehicle_hazards_enabled() {
            match world.vehicle_speed_limit(v.id) {
                Some(0) => tr("바퀴 지지 불가   ", "No wheel support   "),
                Some(1) => tr("속도 제한 1   ", "Speed limit 1   "),
                _ => "",
            }
            .to_owned()
        } else {
            String::new()
        };
        let gap = if !first.is_empty() && world.vehicle_refrigeration_enabled() {
            " "
        } else {
            "   "
        };
        let mut line = if pedal_only {
            format!(
                "{first}{} {:+}{gap}{engine}{gap}{lights}",
                arrow(v.facing),
                v.speed
            )
        } else {
            format!(
                "{first}{} {:+}{gap}{engine}{gap}{lights}{gap}{}/{} kJ",
                arrow(v.facing),
                v.speed,
                world.vehicle_charge(v.id),
                world.vehicle_capacity(v.id).unwrap_or_default()
            )
        };
        if world.cruise_enabled() {
            use crt_core::vehicles::AutopilotMode;
            if let Some(target) = world.vehicle_cruise(v.id) {
                line.push_str(&format!(" {} {target:+}", tr("순항", "Cruise")));
            }
            match world.vehicle_autopilot_mode(v.id) {
                AutopilotMode::Follow => line.push_str(&format!(" {}", tr("추적", "Follow"))),
                AutopilotMode::Patrol => line.push_str(&format!(" {}", tr("순찰", "Patrol"))),
                AutopilotMode::Off => {}
            }
            if world.vehicle_remote_controlled(v.id) {
                line.push_str(&format!(" {}", tr("원격", "Remote")));
            }
        }
        line
    }
}

/// Compact freshness tag for `$ -> T` cargo rows so 56-column screens keep
/// the hold name and temperature visible while flagging spoiled items (`#537`).
fn cargo_freshness(lang: Language, food: crt_core::FoodState) -> Option<String> {
    use crt_core::Freshness;
    let state = match food.freshness {
        Freshness::Stable => return None,
        Freshness::Fresh => lang.text("신선", "Fresh"),
        Freshness::Ordinary => lang.text("보통", "Good"),
        Freshness::GoingBad => lang.text("곧 상함", "Going bad"),
        Freshness::Rotten => return Some(lang.text("부패", "Rotten").into()),
    };
    let Some(left) = food.remaining_seconds() else {
        return Some(format!("{state} ({})", lang.text("정지", "paused")));
    };
    let span = if left >= 86_400 {
        format!("{}d", left / 86_400)
    } else if left >= 3_600 {
        format!("{}h", left / 3_600)
    } else {
        format!("{}m", left / 60)
    };
    Some(format!("{state} {span}"))
}

impl View {
    pub(super) fn vehicle_feedback(
        &self,
        game: &Mission,
        place: impl Into<Place>,
    ) -> Option<String> {
        let place = place.into();
        let width = place.width();
        let key = place.keys("$ ");
        let world = &game.world;
        let lang = self.language;
        let tr = |ko, en| lang.text(ko, en);
        // A backfire of the last action, on any vehicle of this map.
        let banged = game.last.is_some_and(|(_, cost)| {
            let start = world.elapsed_moves().saturating_sub(cost);
            world
                .vehicles()
                .filter(|v| world.deck_here(v).zone == world.active_zone())
                .filter_map(|v| world.vehicle_backfire(v.id))
                .any(|second| second * u64::from(MOVES_PER_TURN) > start)
        });
        let bang = || {
            fit_name(
                &format!(
                    "{key}{}",
                    tr(
                        "역화! 엔진에서 큰 폭음이 났습니다",
                        "Backfire! A loud bang from the engine",
                    )
                ),
                width,
            )
        };
        if let Some(report) = game.vehicle_report() {
            let v = world.vehicle(report.id)?;
            let time = seconds(report.moves);
            if let Some(hit) = world.wheel_hit().filter(|hit| hit.vehicle == v.id) {
                let kind = if hit.exploded {
                    tr("바퀴 폭발 · 정지", "Wheel blast / stopped")
                } else if hit.after == 0 {
                    tr("펑크 · 정지", "Puncture / stopped")
                } else {
                    tr("바퀴 함정", "Wheel trap")
                };
                let name = hit
                    .identified
                    .as_deref()
                    .and_then(|id| world.map().catalog().trap(id))
                    .map(|t| lang.trap_name(t))
                    .unwrap_or_else(|| tr("알 수 없음", "unknown"));
                return Some(fit_name(
                    &format!(
                        "{kind}   {}→{} HP   {name}   {time}s",
                        hit.before, hit.after
                    ),
                    width,
                ));
            }
            if report.collision {
                return Some(format!(
                    "{}   {}   {time}s",
                    tr("충돌", "Collision"),
                    arrow(v.facing)
                ));
            }
            if banged {
                return Some(bang());
            }
            if report.input == VehicleInput::Drive && report.produced > 0 {
                return Some(fit_name(
                    &format!(
                        "{key}{} {}   {} {:+}   {time}s",
                        tr("떨어진 케이블", "Cables dropped"),
                        report.produced,
                        arrow(v.facing),
                        v.speed
                    ),
                    width,
                ));
            }
            if report.input == VehicleInput::Drive && world.vehicle_tow_struggles(v.id) {
                return Some(fit_name(
                    &format!(
                        "{key}{}   {} {:+}   {time}s",
                        tr("견인 힘 부족", "Straining to tow"),
                        arrow(v.facing),
                        v.speed
                    ),
                    width,
                ));
            }
            if let Some(start) = report.ignition {
                use crt_core::vehicles::Start;
                let pedal_only = world.vehicle_is_pedal_only(v.id);
                let text = match start {
                    Start::Started if pedal_only => tr("페달 시작", "Started pedaling"),
                    Start::Started => tr("시동 걸림", "Engine started"),
                    Start::Partly => tr("일부 엔진만 시동", "Only some engines started"),
                    Start::NoPower => tr("배터리 부족, 시동 실패", "Battery too weak to start"),
                    Start::Grinding => tr("엔진이 헛돌아 시동 실패", "Engine grinds, no start"),
                    Start::Fault => tr("엔진 결함, 시동 실패", "Engine fault, no start"),
                    Start::Interrupted => tr("시동이 중단됨", "Start interrupted"),
                };
                let line = if pedal_only {
                    format!("{key}{text}   {time}s")
                } else {
                    format!("{key}{text}   {time}s   {} kJ", world.vehicle_charge(v.id))
                };
                return Some(fit_name(&line, width));
            }
            if let Some(tank) = report.tank {
                let action = if tank.drain {
                    tr("탱크에서 꺼냄", "Drained tank")
                } else {
                    tr("탱크에 채움", "Filled tank")
                };
                return Some(fit_name(
                    &format!(
                        "{key}{action} #{}   ×{}   {time}s",
                        tank.part + 1,
                        report.transferred
                    ),
                    width,
                ));
            }
            if let Some(cable) = report.cable {
                let action = match (world.is_tow_cable(cable.item), report.produced) {
                    (false, 0) => tr("케이블 연결", "Cable connected"),
                    (false, _) => tr("케이블 회수", "Cable recovered"),
                    (true, 0) => tr("견인줄 연결", "Tow line attached"),
                    (true, _) => tr("견인줄 회수", "Tow line recovered"),
                };
                let other = if cable.other == v.id {
                    tr("전력망", "grid").into()
                } else {
                    format!("#{}", cable.other)
                };
                return Some(fit_name(
                    &format!("{key}{action}  #{} ↔ {other}   {time}s", v.id),
                    width,
                ));
            }
            if report.input != VehicleInput::Drive {
                let detail = if let Some(part) = report.cooler {
                    let state = if v.cooling_parts.contains(&part) {
                        tr("켬", "on")
                    } else {
                        tr("끔", "off")
                    };
                    format!(" #{} {state}", part + 1)
                } else if report.input.transfer() {
                    format!(" +{}", report.transferred)
                } else if report.interrupted {
                    format!(" {}", tr("중단됨", "interrupted"))
                } else {
                    String::new()
                };
                return Some(fit_name(
                    &format!(
                        "{key}{}{detail}   {time}s   {} kJ",
                        lang.vehicle_tab(report.input),
                        world.vehicle_charge(v.id)
                    ),
                    width,
                ));
            }
        }
        if banged {
            return Some(bang());
        }
        if let Some(v) = world.boarded_vehicle().filter(|_| place != Place::Log) {
            return Some(fit_name(
                &format!("$  {}", lang.vehicle_state(world, v)),
                width,
            ));
        }
        None
    }

    pub(super) fn vehicle_panel(&self, session: &Session, cols: u16, rows: u16) -> Vec<String> {
        use VehicleInput::*;
        let game = &session.mission;
        let world = &game.world;
        let lang = self.language;
        let tr = |ko, en| lang.text(ko, en);
        let menu = &session.vehicle;
        let vehicles = VehicleMenu::listed(world);
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let close = line(tr(
            "$ / Esc 닫기   P 저장   R 재시작   Q 종료",
            "$ / Esc back   P save   R restart   Q quit",
        ));
        let title = self.paint(
            RUST,
            line(&format!(
                "{}   {}   {}",
                tr("차량", "VEHICLE"),
                if world.passenger_only() && menu.input == Drive {
                    tr("동승", "Passenger")
                } else {
                    lang.vehicle_tab(menu.input)
                },
                tr("일시 정지", "PAUSED")
            )),
        );
        let assembly = world.vehicle_assembly_enabled() && world.boarded_vehicle().is_none();
        let actions = line(tr(
            "N 새 차체   H 연장   Z 접기   V 펼치기",
            "N new chassis   H extend   Z fold   V unfold",
        ));
        if menu.input.independent() {
            let mut lines = vec![title, rule.clone()];
            let choices = if menu.input == Build {
                world
                    .initial_frames()
                    .into_iter()
                    .map(|(part, item)| {
                        format!(
                            "{}   {}",
                            lang.vehicle_part_name(world, part),
                            lang.item_name_by_id(world.map().catalog(), item)
                        )
                    })
                    .collect::<Vec<_>>()
            } else {
                world
                    .folded_vehicles()
                    .map(|(v, item)| {
                        let (mg, ml) = world.dimensions(item);
                        format!(
                            "#{}  {}   {} g   {ml} ml",
                            item.id,
                            lang.vehicle_name(world, v),
                            mg / 1000
                        )
                    })
                    .chain(world.unfoldable_items().into_iter().map(|item| {
                        let (mg, ml) = world.dimensions(item);
                        format!(
                            "#{}  {}   {} g   {ml} ml",
                            item.id,
                            lang.item_name_of(world, item.kind),
                            mg / 1000
                        )
                    }))
                    .collect::<Vec<_>>()
            };
            if choices.is_empty() {
                lines.push(line(if menu.input == Build {
                    tr(
                        "주변에 시작 프레임이 없습니다.",
                        "No starter frame in reach.",
                    )
                } else {
                    tr(
                        "주변에 접은 차량이 없습니다.",
                        "No folded vehicle in reach.",
                    )
                }));
            }
            let page = usize::from(rows.saturating_sub(12)).max(1);
            for (i, choice) in choices
                .iter()
                .enumerate()
                .skip(menu.index / page * page)
                .take(page)
            {
                let mark = if i == menu.index { ">" } else { " " };
                lines.push(self.paint(
                    if i == menu.index { AMBER } else { WATER },
                    line(&format!("{mark} {}   {choice}", i + 1)),
                ));
            }
            lines.push(rule);
            lines.push(line(&format!(
                "W/A/S/D  {} {}    J/K {}    . {}",
                tr("놓을 방향", "place"),
                arrow(menu.heading()),
                tr("선택", "select"),
                tr("실행", "confirm")
            )));
            if menu.blocked {
                lines.push(self.paint(
                    DANGER,
                    line(tr(
                        "빈 땅과 재료를 확인하세요.",
                        "Check the site and materials.",
                    )),
                ));
            }
            lines.push(close);
            return lines;
        }
        let Some(v) = vehicles.get(menu.vehicle) else {
            return vec![
                title,
                rule,
                if assembly {
                    line(tr(
                        "N 새 차체 조립   V 접은 차량 펼치기",
                        "N start a chassis   V unfold vehicle",
                    ))
                } else {
                    line(tr(
                        "차량(V) 옆으로 이동하세요.",
                        "Stand next to a vehicle (V).",
                    ))
                },
                close,
            ];
        };
        let (used, storage) = world.vehicle_storage(v.id).unwrap_or_default();
        let holds = world.cargo_holds(v.id);
        let coolers = world.vehicle_coolers(v.id);
        let data = world.map().catalog();
        let fuel = v
            .parts
            .iter()
            .filter_map(|part| part.fuel.as_deref())
            .next()
            .map_or(String::new(), |id| {
                format!("   {} {}", lang.item_name_by_id(data, id), v.fuel(id))
            });
        let mut lines = vec![
            title,
            self.paint(
                MINT,
                line(&format!(
                    "[ ] {}/{}   #{}   {}{}",
                    menu.vehicle + 1,
                    vehicles.len(),
                    v.id,
                    lang.vehicle_name(world, v),
                    if v.has_decks() {
                        format!(" · {}", lang.deck_name(v.level()))
                    } else {
                        String::new()
                    }
                )),
            ),
            line(&lang.vehicle_state(world, v)),
            line(&format!(
                "{} {used}/{storage} ml{fuel}",
                tr("화물", "Cargo")
            )),
            rule.clone(),
        ];
        let mut empty_transfer = false;
        if let Some(identity) = &world.lead_deck(v).identity {
            let owner = identity
                .owner
                .as_deref()
                .map(|id| lang.faction_name(world, id));
            let owner = owner.unwrap_or_else(|| tr("없음", "None").to_owned());
            lines.push(line(&format!("{} {owner}", tr("소유", "Owner"))));
        }
        if menu.input == Drive {
            let sources = lang.power_sources(world, v.id);
            let sources = sources.map(|text| line(&text));
            if world.wheel_hit().is_some_and(|hit| hit.vehicle == v.id) {
                if let Some(text) = self.vehicle_feedback(game, width) {
                    lines[4] = self.paint(RUST, line(&text));
                }
            }
            lines.extend(sources);
            if world.rider() && world.can_take_wheel() {
                lines.push(self.paint(
                    AMBER,
                    line(tr("B 운전대 잡기   L 조명", "B take the wheel   L lights")),
                ));
            } else if world.passenger_only() {
                lines.push(self.paint(AMBER, line(tr("B 하차   L 조명", "B exit   L lights"))));
            } else {
                // At the wheel one can also let go of it.
                let lets_go = world.walks_aboard() && world.boarded_vehicle().is_some();
                let cools = world.compartment_cooling_enabled() && !coolers.is_empty();
                lines.extend([
                    self.paint(
                        AMBER,
                        line(if lets_go && cools {
                            tr(
                                "B 하차 E 시동 L 조명 J 냉장·냉동 0 운전대 놓기",
                                "B exit  E engine  L lights  J coolers  0 let go",
                            )
                        } else if lets_go {
                            tr(
                                "B 하차   E 시동 전환   L 조명   0 운전대 놓기",
                                "B exit   E engine   L lights   0 let go",
                            )
                        } else if cools {
                            tr(
                                "B 승하차  E 시동  L 조명  J 냉장·냉동",
                                "B board/exit  E engine  L lights  J coolers",
                            )
                        } else {
                            tr(
                                "B 승하차   E 시동 전환   L 조명",
                                "B board / exit   E engine   L lights",
                            )
                        }),
                    ),
                    line(if world.lead_deck(v).locked() {
                        tr(
                            "잠김: ' 작업 메뉴에서 점화선을 직결하세요",
                            "Locked: hotwire it from the work menu (')",
                        )
                    } else if world.cruise_pedal_target(v.id).is_some() {
                        tr(
                            "W/S 목표 속도   A/D 회전   . 한 턴 주행",
                            "W/S target speed   A/D turn   . drive one turn",
                        )
                    } else {
                        tr(
                            "W/S 가속·후진   A/D 회전   . 관성 주행",
                            "W/S accelerate/reverse   A/D turn   . coast",
                        )
                    }),
                ]);
                if world.flight_report(v.id).is_some() {
                    lines.push(line(tr("< 상승   > 하강", "< ascend   > descend")));
                }
                lines.extend([line(tr(
                    "5 제동   정차 후에만 차량 작업 가능",
                    "5 brake   Stop before working on the vehicle.",
                ))]);
            }
            lines.extend([
                rule.clone(),
                line(if world.tank_liquids_enabled() {
                    tr(
                        "O 싣기   T 꺼내기   F 주유   - 탱크",
                        "O store   T retrieve   F refuel   - tanks",
                    )
                } else {
                    tr(
                        "O 싣기   T 꺼내기   F 주유",
                        "O store   T retrieve   F refuel",
                    )
                }),
                line(if world.vehicle_cables_enabled() {
                    tr(
                        "C 차량 → 전지   U 전지 → 차량   = 케이블",
                        "C vehicle → cell   U cell → vehicle   = cables",
                    )
                } else {
                    tr(
                        "C 차량 → 전지   U 전지 → 차량",
                        "C vehicle → cell   U cell → vehicle",
                    )
                }),
            ]);
            // The devices have a list of their own, for the whole crew.
            let count = devices(game, v).count();
            let list = format!("{} {count}", tr("장치", "Devices"));
            let list = format!("{list}: Esc→9/F1");
            if world.passenger_only() {
                if count > 0 {
                    lines.push(line(&list));
                }
            } else if count > 0 {
                let work = tr("M 수리  X 분리  I 설치", "M repair  X remove  I install");
                lines.push(line(&format!("{work}   {list}")));
            } else {
                lines.push(line(tr(
                    "M 수리   X 분리   I 설치",
                    "M repair   X remove   I install",
                )));
            }
            for (kind, label) in [
                (Cooling::Fridge, tr("Y 냉장", "Y fridge")),
                (Cooling::Freezer, tr("K 냉동", "K freezer")),
            ] {
                let mut units = coolers.iter().filter(|h| h.cooling == kind);
                let watts: u64 = units
                    .clone()
                    .filter(|h| h.working)
                    .map(|h| u64::from(h.watts))
                    .sum();
                let draw: u64 = units
                    .clone()
                    .filter(|h| h.enabled)
                    .map(|h| u64::from(h.watts))
                    .sum();
                let state = if world.compartment_cooling_enabled() && draw > 0 && draw < watts {
                    tr("일부 켬", "partial")
                } else if draw > 0 {
                    tr("켬", "on")
                } else if watts > 0 {
                    tr("끔", "off")
                } else {
                    tr("고장", "broken")
                };
                if units.next().is_some() {
                    lines.push(line(&format!("{label}  {state}   {draw}/{watts} W")));
                }
            }
            if assembly {
                lines.push(actions);
            }
        } else if menu.input == Fold {
            lines.push(line(tr(
                "적재함을 비우고 시동과 조명을 꺼야 합니다.",
                "Empty cargo and turn off the engine and lights.",
            )));
            lines.push(line(tr(
                "모든 부품이 접이식이면 . 으로 접습니다.",
                "Press . to fold if all parts are foldable.",
            )));
        } else {
            if menu.input == Store && !holds.is_empty() {
                let target = match menu.hold.and_then(|i| holds.get(i)) {
                    None => tr("자동", "Automatic").to_owned(),
                    Some(h) => format!(
                        "#{} {}  {}/{} ml  {}°C",
                        h.part + 1,
                        v.parts
                            .get(h.part)
                            .map_or(h.name, |p| lang.vehicle_part_name(world, &p.part)),
                        h.used_ml,
                        h.capacity_ml,
                        h.temperature.temperature_c
                    ),
                };
                lines.push(line(&format!("< > {}  {target}", tr("적재칸", "Hold"))));
            }
            if menu.input == Cables {
                let total = world.vehicle_network_charge_j(v.id).unwrap_or_default() / 1000;
                lines.push(line(&format!(
                    "{} {total} kJ   {}",
                    tr("전력망", "Network"),
                    tr("거리/한계 (칸)", "distance/range (tiles)")
                )));
            }
            let reserve = if menu.input == Tanks { 18 } else { 15 };
            let page = usize::from(rows.saturating_sub(reserve)).max(1);
            let start = menu.index / page * page;
            let mut row = |i: usize, text: String| {
                let (marker, color) = if i == menu.index {
                    ('>', AMBER)
                } else {
                    (' ', WATER)
                };
                lines.push(self.paint(color, line(&format!("{marker} {}   {text}", i + 1))));
            };
            if menu.input == Tanks {
                let options = world.vehicle_tank_options(v.id);
                empty_transfer = options.is_empty();
                for (i, choice) in options.iter().enumerate().skip(start).take(page) {
                    let action = if choice.drain {
                        tr("꺼내기", "Drain")
                    } else {
                        tr("채우기", "Fill")
                    };
                    let arrow = if choice.drain { '→' } else { '←' };
                    let liquid_name = lang.item_name_by_id(data, &choice.liquid);
                    row(
                        i,
                        format!(
                            "{action} #{} {arrow} #{}  {liquid_name} ×{}",
                            choice.part + 1,
                            choice.item,
                            choice.available
                        ),
                    );
                }
                if let Some(choice) = options.get(menu.index) {
                    let part = &v.parts[choice.part];
                    lines.push(line(&lang.tank_status(world, v, choice.part)));
                    if let Some(liquid) = part.liquid {
                        lines.push(line(&format!(
                            "{} {}s   {} {}s",
                            tr("부패", "Rot"),
                            liquid.rot_seconds,
                            tr("점검", "Checked"),
                            liquid.last_rot_check
                        )));
                    }
                    if let Some(item) = world.instance(choice.item) {
                        let place = if item.position.is_some() {
                            tr("바닥", "ground")
                        } else {
                            tr("소지", "carried")
                        };
                        let contents = world.contents(item.id);
                        let count = contents.map_or(0, |stack| stack.charges);
                        let poison = contents
                            .filter(|stack| stack.poison > 0)
                            .map(|stack| format!("  {} {}", tr("독", "Poison"), stack.poison))
                            .unwrap_or_default();
                        lines.push(line(&format!(
                            "{} #{}   {place}{poison}  {} ×{count}",
                            tr("용기", "Vessel"),
                            item.id,
                            lang.item_name_of(world, item.kind)
                        )));
                    }
                } else {
                    let tanks = VehicleMenu::tanks(world, v);
                    lines.push(line(if tanks.is_empty() {
                        tr(
                            "차량에 액체 탱크가 없습니다.",
                            "No liquid tanks on this vehicle.",
                        )
                    } else {
                        tr(
                            "옮길 수 있는 용기와 탱크가 없습니다.",
                            "No compatible tank and vessel in reach.",
                        )
                    }));
                    if !tanks.is_empty() {
                        lines.push(line(tr(
                            "꺼내려면 호스가 필요합니다.",
                            "Draining a tank requires a hose.",
                        )));
                    }
                    for index in tanks.into_iter().take(page) {
                        lines.push(line(&lang.tank_status(world, v, index)));
                    }
                }
            } else if menu.input == Cables {
                let options = world.vehicle_cable_options(v.id);
                empty_transfer = options.is_empty();
                for (i, choice) in options.iter().enumerate().skip(start).take(page) {
                    let action = match (choice.tow, choice.disconnect) {
                        (false, true) => tr("회수", "Recover"),
                        (false, false) => tr("연결", "Connect"),
                        (true, true) => tr("견인 해제", "Untow"),
                        (true, false) => tr("견인", "Tow"),
                    };
                    let cable_name = lang.item_name_by_id(data, &choice.cable);
                    let text = if choice.other == v.id {
                        format!("{action} {}  {cable_name}", tr("전력망", "grid"))
                    } else {
                        format!(
                            "{action} #{}  {}/{}  {cable_name}",
                            choice.other, choice.distance, choice.reach
                        )
                    };
                    row(i, text);
                }
                if let Some(choice) = options.get(menu.index) {
                    if choice.other == v.id {
                        lines.push(line(&match world.grid_cable_energy(choice.item) {
                            Some((stored, capacity)) => {
                                format!("{} {stored}/{capacity} kJ", tr("전력망", "Grid"))
                            }
                            None => tr("전력망 없음", "No grid").into(),
                        }));
                    } else if let Some(other) = world.vehicle(choice.other) {
                        let name = lang.vehicle_name(world, other);
                        lines.push(line(&format!(
                            "{} #{}   {} kJ   {name}",
                            tr("물품", "Item"),
                            choice.item,
                            world.vehicle_charge(other.id)
                        )));
                    }
                } else {
                    lines.push(line(tr(
                        "케이블을 소지하고 두 차량을 범위 안에 세우세요.",
                        "Carry a cable and park both vehicles in range.",
                    )));
                }
            } else if menu.input == Coolers {
                for (i, h) in coolers.iter().enumerate().skip(start).take(page) {
                    let status = if !h.working {
                        tr("고장", "broken")
                    } else if h.enabled {
                        tr("켬", "on")
                    } else {
                        tr("끔", "off")
                    };
                    let draw = if h.enabled { h.watts } else { 0 };
                    row(
                        i,
                        format!(
                            "#{} {status} {draw}/{} W {}°C  {}",
                            h.part + 1,
                            h.watts,
                            h.temperature.temperature_c,
                            v.parts
                                .get(h.part)
                                .map_or(h.name, |p| lang.vehicle_part_name(world, &p.part))
                        ),
                    );
                }
            } else if menu.input.work() {
                for (i, part) in v.parts.iter().enumerate().skip(start).take(page) {
                    let [x, y] = part.offset;
                    let mut notes = self
                        .language
                        .part_notes(part.systems.blood(), part.systems.label());
                    if world.door_fittings_enabled() && part.systems.is_locked() {
                        notes.push_str(tr("  잠김", "  locked"));
                    }
                    let part_name = lang.vehicle_part_name(world, &part.part);
                    row(i, format!("({x},{y})  HP {}   {part_name}{notes}", part.hp));
                }
            } else {
                let items = menu.items(world, v);
                for (i, it) in items.iter().enumerate().skip(start).take(page) {
                    let id = it.id;
                    let name = self.line_name(game, *it);
                    let liquid = world.contents(id).or_else(|| world.cargo_contents(id));
                    let liquid = liquid.map_or_else(String::new, |liquid| {
                        format!(
                            " {} ×{}",
                            lang.item_name_of(world, liquid.kind),
                            liquid.charges
                        )
                    });
                    let detail = if let Some(h) = holds.iter().find(|h| h.items.contains(&id)) {
                        let age = h
                            .food
                            .get(&id)
                            .and_then(|f| cargo_freshness(lang, *f))
                            .map(|label| format!("  {label}"))
                            .unwrap_or_default();
                        format!(
                            "{liquid}  #{} {} {}°C{age}",
                            h.part + 1,
                            v.parts
                                .get(h.part)
                                .map_or(h.name, |p| lang.vehicle_part_name(world, &p.part)),
                            h.temperature.temperature_c
                        )
                    } else if let Some(cell) = world.battery(id) {
                        format!(" {}/{} kJ", cell.charges, cell.capacity)
                    } else {
                        liquid
                    };
                    // Before the hold text, which is cut first.
                    let mark = nested_mark(lang, world, id);
                    row(i, format!("#{id}  {name}{mark}{detail}"));
                }
                if items.is_empty() {
                    empty_transfer = menu.input.transfer();
                    lines.push(line(tr("사용할 물품이 없습니다.", "No eligible items.")));
                }
            }
            if menu.input == Extend {
                let (keys, up) = if world.vehicle_decks_enabled() {
                    ("W/A/S/D ^", menu.upward())
                } else {
                    ("W/A/S/D", false)
                };
                lines.push(line(&format!(
                    "{keys}   {} {}   {}",
                    tr("차체 기준", "local"),
                    if up {
                        tr("위층", "deck above").to_owned()
                    } else {
                        arrow(menu.heading()).to_string()
                    },
                    tr("기본값은 선택 부품", "default selected part")
                )));
            }
            if matches!(menu.input, Install | Extend) {
                let cursor = if menu.editing { "_" } else { "" };
                let tail = super::fit_tail(&menu.part, width.saturating_sub(16));
                lines.push(line(&format!(
                    "{} {tail}{cursor}",
                    tr("< > 부품  / ID", "< > parts  / ID"),
                )));
                if !menu.part.is_empty() && menu.input == Install {
                    if let Some(target) = v.parts.get(menu.index) {
                        let work = crt_core::vehicles::VehicleWork::Install {
                            part: menu.part.clone(),
                            offset: target.offset,
                        };
                        if let Some(reason) = world.vehicle_work_preview_reason(v.id, &work) {
                            lines.push(self.paint(DANGER, line(&reason)));
                        }
                    }
                }
            } else if menu.input == Remove {
                let work = crt_core::vehicles::VehicleWork::Remove(menu.index);
                if let Some(reason) = world.vehicle_work_preview_reason(v.id, &work) {
                    lines.push(self.paint(DANGER, line(&reason)));
                }
            } else if menu.input.transfer() && !empty_transfer {
                let amount = menu
                    .amount
                    .map_or_else(|| tr("최대", "Max").into(), |n| n.to_string());
                lines.push(line(&format!("{} {amount}", tr("* 수량", "* amount"))));
            }
            // BN names the jack, or the strength that does without one.
            let work = match menu.input {
                Install | Extend if !menu.part.is_empty() => Some(menu.part.clone()),
                Extend => v.parts.get(menu.index).map(|p| p.part.clone()),
                _ => None,
            }
            .map(|part| crt_core::vehicles::VehicleWork::Install {
                part,
                offset: [0, 0],
            })
            .or_else(|| {
                (menu.input == Remove)
                    .then_some(crt_core::vehicles::VehicleWork::Remove(menu.index))
            });
            if let Some(need) = work.and_then(|work| world.vehicle_jacking(v.id, &work)) {
                let text = format!(
                    "{} {} {} {}  ({})",
                    if need.lift {
                        tr("필요: 인양기", "Needs lift")
                    } else {
                        tr("필요: 잭", "Needs jack")
                    },
                    need.level,
                    tr("또는 힘", "or strength"),
                    need.strength,
                    if need.met() {
                        tr("충족", "met")
                    } else {
                        tr("부족", "missing")
                    }
                );
                let text = line(&text);
                lines.push(if need.met() {
                    text
                } else {
                    self.paint(DANGER, text)
                });
            }
        }
        if menu.blocked && world.rider() && menu.input == Drive {
            let moving = v.speed != 0;
            let reason = match menu.refused {
                Some('b') if moving => tr(
                    "달리는 차량에서 내릴 수 없습니다.",
                    "You cannot leave a moving vehicle.",
                ),
                Some('b') if world.vehicle_is_pedal_only(v.id) => tr(
                    "페달을 멈추기 전에는 내릴 수 없습니다.",
                    "Stop pedaling before you leave.",
                ),
                Some('b') => tr(
                    "시동을 끄기 전에는 내릴 수 없습니다.",
                    "Stop the engine before you leave.",
                ),
                _ if !world.at_controls() => tr(
                    "여기서는 운전할 수 없습니다. 운전대로 가십시오.",
                    "You can't drive from here. You need controls.",
                ),
                _ => tr(
                    "먼저 B로 운전대를 잡으십시오.",
                    "Take the wheel with B first.",
                ),
            };
            lines.push(self.paint(DANGER, line(reason)));
        } else if menu.blocked {
            let burning = menu.input == Store
                && menu
                    .items(world, v)
                    .get(menu.index)
                    .is_some_and(|it| world.fuse_burning(it.id));
            let take_error = (menu.input == Take)
                .then(|| {
                    menu.items(world, v)
                        .get(menu.index)
                        .and_then(|it| world.cargo_pickup_outcome(it.id))
                })
                .flatten();
            let reason = if burning {
                tr(
                    "불붙은 폭발물은 실을 수 없습니다.",
                    "A burning fuse cannot be stowed.",
                )
            } else {
                match take_error {
                    Some(crt_core::Outcome::NoStorage) => tr(
                        "가방 용량이 부족하여 꺼낼 수 없습니다.",
                        "Not enough storage space to carry that.",
                    ),
                    Some(crt_core::Outcome::TooHeavy) => {
                        tr("너무 무거워 들 수 없습니다.", "Too heavy to carry.")
                    }
                    Some(crt_core::Outcome::NeedsContainer) => {
                        tr("담을 용기가 필요합니다.", "You need a container for that.")
                    }
                    _ => tr(
                        "위치·차량 상태·필요 물품을 확인하세요.",
                        "Check position, vehicle state and supplies.",
                    ),
                }
            };
            lines.push(self.paint(DANGER, line(reason)));
        }
        // A named truck with both switches and an error still needs a
        // visible close/save row below the three-line map header.
        if menu.input != Drive || lines.len() + 5 <= usize::from(rows) {
            lines.push(rule);
        }
        if menu.editing {
            lines.push(line(tr(
                "부품 ID 입력   Enter / . 확정",
                "Enter a part ID   Enter / . confirm",
            )));
            lines.push(line(tr(
                "Backspace 지우기   Esc 취소",
                "Backspace erase   Esc cancel",
            )));
        } else {
            if empty_transfer {
                lines.push(line(tr("G 차량 메뉴", "G Vehicle menu")));
            } else if menu.input != Drive {
                lines.push(line(if world.passenger_only() {
                    tr(
                        "J/K 선택   숫자 행   . 실행   G 차량",
                        "J/K select   number row   . confirm   G vehicle",
                    )
                } else if menu.input == Coolers {
                    tr(
                        "J/K 선택   숫자 행   . 전원 전환   G 운전",
                        "J/K select   number row   . toggle   G drive",
                    )
                } else {
                    tr(
                        "J/K 선택   숫자 행   . 실행   G 운전",
                        "J/K select   number row   . confirm   G drive",
                    )
                }));
            }
            lines.push(close);
        }
        lines
    }
}
