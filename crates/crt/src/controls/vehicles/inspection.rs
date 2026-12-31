//! Inspect one vehicle in its own axes. The player selects a physical mount,
//! and work continues in the existing vehicle console or device list.
use super::*;
use crate::view::screen::unprintable;
use crt_core::{vehicles::ENGINE_FAULTS, Point};
use std::collections::BTreeMap;

pub(crate) const INSPECTION: PanelDef = PanelDef {
    id: "vehicle-inspection",
    key: None,
    label: ("차량 조사", "Examine vehicle"),
    available: |game| game.mission.scenario_world() && !game.mission.phase.finished(),
    open: |_| Step::Free,
    content: inspection,
    choose: change_text,
};

/// Coordinates on the blueprint, in squares, with the front pointing up.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct VehiclePlan {
    name: String,
    summary: Vec<String>,
    mounts: Vec<Mount>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Mount {
    x: i32,
    y: i32,
    symbol: char,
    condition: u8,
    #[serde(serialize_with = "crate::client::row_id::serialize")]
    row: u64,
    parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Part {
    name: String,
    hp: u16,
    max: u16,
    detail: String,
}

impl VehiclePlan {
    pub(crate) fn tidy(&mut self) {
        let clean = |text: &mut String| text.retain(|ch| !unprintable(ch));
        clean(&mut self.name);
        self.summary.iter_mut().for_each(clean);
        for part in self.mounts.iter_mut().flat_map(|m| &mut m.parts) {
            clean(&mut part.name);
            clean(&mut part.detail);
        }
    }
}

/// Removing a part changes later part indices. A delayed command or replay
/// must stay with the same vehicle and the same position on its chassis.
fn row_id(id: u32, [forward, right]: [i16; 2]) -> u64 {
    (u64::from(id) << 32) | (u64::from(forward as u16) << 16) | u64::from(right as u16)
}

fn mount_index(v: &Vehicle, row: u64) -> Option<usize> {
    v.parts.iter().position(|p| row_id(v.id, p.offset) == row)
}

fn mount(game: &Session, row: u64) -> Option<(u32, usize)> {
    let id = (row >> 32) as u32;
    let v = game.mission.world.vehicle(id)?;
    let index = mount_index(v, row)?;
    v.parts
        .iter()
        .filter_map(|p| v.position(p.offset))
        .find_map(|at| game.vehicle_examine_target(id, at))?;
    Some((id, index))
}

impl PanelMenu {
    fn inspecting<'a>(&self, game: &'a Session) -> Option<(&'a Vehicle, Point)> {
        if self.edge_vehicle_page().is_some() {
            return self.edge_inspection_target(game);
        }
        let (id, at) = self.vehicle_page()?;
        Some((game.vehicle_examine_target(id, at)?, at))
    }

    pub(in crate::controls) fn valid_inspection(&self, game: &Session) -> bool {
        if self.id != INSPECTION.id {
            return true;
        }
        let Some((v, _)) = self.inspecting(game) else {
            return false;
        };
        self.cursor.is_none()
            && self.row.map_or(true, |row| mount_index(v, row).is_some())
            && self.edit.as_ref().map_or(true, |e| {
                e.is_filter()
                    || (self.edge_vehicle_page().is_none()
                        && game.mission.world.can_label_vehicle(v.id)
                        && self.row.is_some()
                        && e.limit == TEXT_BYTES
                        && matches!(e.field.as_str(), "vehicle-name" | "vehicle-label"))
            })
    }
}

pub(crate) const TEXT_CHARS: usize = 100;
const TEXT_BYTES: usize = 4 * TEXT_CHARS;

fn change_text(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    ensure!(
        game.panel.edge_vehicle_page().is_none(),
        "cross the boundary before editing this vehicle"
    );
    let (id, index) = mount(game, row).context("no such vehicle mount in reach")?;
    let world = &mut game.mission.world;
    ensure!(
        world.can_label_vehicle(id),
        "this vehicle belongs to someone else"
    );
    match deed {
        Deed::Act('e') => Ok(Step::Text {
            field: "vehicle-name",
            label: ("새 차량 이름", "Enter new vehicle name"),
            text: String::new(),
            limit: TEXT_BYTES,
        }),
        Deed::Act('a') => {
            let v = world.vehicle(id).context("missing vehicle")?;
            let offset = v.parts[index].offset;
            let label = v
                .parts
                .iter()
                .filter(|p| p.offset == offset)
                .find_map(|p| p.systems.label());
            Ok(Step::Text {
                field: "vehicle-label",
                label: ("이 위치의 새 표식", "New label for this mount"),
                text: label.unwrap_or_default().to_owned(),
                limit: TEXT_BYTES,
            })
        }
        Deed::Text { field, text } => {
            ensure!(
                text.len() <= TEXT_BYTES
                    && text.chars().count() <= TEXT_CHARS
                    && !text.contains(unprintable),
                "invalid vehicle text"
            );
            let changed = match field.as_str() {
                "vehicle-name" => world.rename_vehicle(id, text)?,
                "vehicle-label" => world.relabel_vehicle_mount(id, index, text)?,
                _ => bail!("unknown vehicle text field"),
            };
            Ok(if changed { Step::Changed } else { Step::Free })
        }
        _ => bail!("choose a vehicle name or label"),
    }
}

/// The mass, the lift and the speeds of an aircraft, as BN's vehicle window
/// has them. Nothing for other vehicles.
pub(super) fn flight_lines(world: &World<'_>, id: u32, lang: Language) -> Vec<String> {
    let tr = |ko, en| lang.text(ko, en);
    let Some(craft) = world.flight_sheet(id) else {
        return Vec::new();
    };
    let kmh = |cms: u32| (f64::from(cms) * 0.036).round();
    let kg = |newton: u32| (f64::from(newton) / 9.806_65).round();
    let mut lines = Vec::new();
    if craft.flying {
        lines.push(format!(
            "{} {}/{} km/h",
            tr("공중 안전/최고 속도", "Air Safe/Top Speed"),
            kmh(craft.safe_speed),
            kmh(craft.max_speed)
        ));
    }
    lines.push(format!("{} {} kg", tr("질량", "Mass"), kg(craft.weight)));
    lines.push(format!(
        "{} {}/{} kg",
        tr(
            "비행 가능한 최대 질량 (작동/정지)",
            "Maximum Lift (act/idle)"
        ),
        kg(craft.lift),
        kg(craft.idle_lift)
    ));
    if craft.takeoff > 0 {
        lines.push(format!(
            "{} {:.0} km/h",
            tr("이륙 속도", "Liftoff Speed"),
            f64::from(craft.takeoff) * 4.0 * 1.609
        ));
    }
    lines
}

fn inspection(game: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let world = &game.mission.world;
    let tr = |ko, en| lang.text(ko, en);
    let mut list = ListPanel::new(INSPECTION.id, tr("차량 조사", "Examine vehicle"));
    let Some((v, _)) = menu.inspecting(game) else {
        return list;
    };
    let Ok(data) = world.map().catalog().vehicle_catalog() else {
        return list;
    };
    let name = lang.vehicle_name(world, v);
    list.title = format!("{} · {name}", list.title);
    let mut mounts = BTreeMap::new();
    for (i, p) in v.parts.iter().enumerate() {
        let Some(def) = data.parts().get(&p.part) else {
            continue;
        };
        let [forward, right] = p.offset;
        let (x, y) = (i32::from(right), -i32::from(forward));
        let slot = mounts.entry((y, x)).or_insert_with(|| Mount {
            x,
            y,
            symbol: '#',
            condition: 100,
            row: row_id(v.id, p.offset),
            parts: Vec::new(),
        });
        if !unprintable(def.symbol) && !def.symbol.is_whitespace() {
            slot.symbol = def.symbol;
        }
        let max = def.durability.max(1);
        let health = u32::from(p.hp.min(max)) * 100 / u32::from(max);
        slot.condition = slot.condition.min(health as u8);
        let mut notes = Vec::new();
        if let Some(label) = p.systems.label() {
            notes.push(label.to_owned());
        }
        if p.hp == 0 {
            notes.push(tr("고장", "Broken").to_owned());
        }
        if p.systems.is_open() {
            notes.push(tr("열림", "Open").to_owned());
        }
        if p.systems.is_locked() {
            notes.push(tr("잠김", "Locked").to_owned());
        }
        if let Some(fuel) = p.fuel.as_deref().filter(|_| p.charges != 0) {
            notes.push(format!(
                "{} ×{}",
                lang.item_name_by_id(world.map().catalog(), fuel),
                p.charges
            ));
        }
        if let Some(faults) = world.vehicle_part_faults(v.id, i) {
            for fault in ENGINE_FAULTS
                .iter()
                .filter(|fault| faults.contains(fault.id))
            {
                notes.push(tr(fault.name_ko, fault.name_en).to_owned());
            }
        }
        slot.parts.push(Part {
            name: lang.vehicle_part_name(world, &p.part).to_owned(),
            hp: p.hp,
            max,
            detail: notes.join(" · "),
        });
    }
    let mounts: Vec<_> = mounts.into_values().collect();
    for at in &mounts {
        let names = at
            .parts
            .iter()
            .map(|part| part.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let mut row = PanelRow::new(
            at.row,
            [
                format!("{} ({:+},{:+})", at.symbol, at.x, at.y),
                names.clone(),
                format!("{}%", at.condition),
            ],
        );
        row.detail = names;
        list.rows.push(row);
    }
    let mut summary = vec![
        format!("{} {}", tr("부품", "Parts"), v.parts.len()),
        tr(
            if v.engine_on {
                "시동 켬"
            } else {
                "시동 끔"
            },
            if v.engine_on {
                "Engine on"
            } else {
                "Engine off"
            },
        )
        .to_owned(),
    ];
    if let Some(total) = world.vehicle_capacity(v.id).filter(|&n| n > 0) {
        summary.push(format!(
            "{} {}/{total} kJ",
            tr("전력", "Battery"),
            v.charge()
        ));
    }
    if let Some((used, total)) = world.vehicle_storage(v.id).filter(|&(_, total)| total > 0) {
        summary.push(format!(
            "{} {:.2}/{:.2} L",
            tr("화물", "Cargo"),
            used as f64 / 1000.0,
            total as f64 / 1000.0
        ));
    }
    summary.extend(flight_lines(world, v.id, lang));
    let remote = menu.edge_vehicle_page().is_some();
    if remote {
        summary.insert(
            0,
            tr(
                "열람 전용 · 조작과 수리는 경계를 건넌 뒤 가능합니다.",
                "View only · Cross the boundary to operate or repair.",
            )
            .to_owned(),
        );
    }
    if menu.edit.is_none() && menu.filter.is_empty() {
        list.vehicle_plan = Some(VehiclePlan {
            name: name.into(),
            summary,
            mounts,
        });
    }
    if remote {
        return list;
    }
    if let Some(index) = menu.row.and_then(|row| mount_index(v, row)) {
        if world.can_label_vehicle(v.id) {
            list.action('e', tr("차량 이름 변경", "Rename vehicle"));
            list.action('a', tr("표식 변경", "Relabel mount"));
        }
        for (key, label) in [
            ('i', tr("설치", "Install")),
            ('r', tr("수리", "Repair")),
            ('m', tr("보수", "Mend")),
            ('o', tr("분리", "Remove")),
            ('f', tr("다시 채우기", "Refill")),
            ('s', tr("흡인", "Siphon")),
        ] {
            if work_at(game, v, index, key).is_some() {
                list.action(key, label);
            }
        }
    }
    list
}

/// Use the selected mount to initialize a work screen. Opening it never
/// confirms the work, consumes supplies or takes ownership.
enum WorkScreen {
    Console(VehicleMenu),
    Mend(u64),
    FindRepair,
}

/// BN's first Repair from an intact mount moves the cursor. Prefer damage
/// that can be repaired with the available materials over a replacement,
/// then use the fraction of lost durability and the original part order.
/// Run the inventory planner only on a key press, not on every redraw.
fn repair_target(game: &Session, v: &Vehicle) -> Option<u64> {
    let world = &game.mission.world;
    let data = world.map().catalog().vehicle_catalog().ok()?;
    v.parts
        .iter()
        .enumerate()
        .filter_map(|(i, part)| {
            let def = data.parts().get(&part.part)?;
            if part.hp >= def.durability {
                return None;
            }
            let damage = u32::from(def.durability - part.hp) * 10_000 / u32::from(def.durability);
            let broken = part.hp == 0;
            let job = if broken { "install" } else { "repair" };
            let ready = game.mission.recipes().is_some_and(|recipes| {
                let Some(rule) = def.requirements.get(job) else {
                    return false;
                };
                let batch = if broken {
                    1
                } else {
                    damage.div_ceil(2500).max(1) as u16
                };
                recipes
                    .resolve(rule)
                    .is_ok_and(|needs| world.check_requirements(recipes, &needs, batch).is_ok())
            });
            let rank = if ready {
                if broken {
                    1
                } else {
                    2
                }
            } else {
                0
            };
            Some((
                (rank, damage, std::cmp::Reverse(i)),
                row_id(v.id, part.offset),
            ))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, row)| row)
}

fn work_at(game: &Session, v: &Vehicle, index: usize, key: char) -> Option<WorkScreen> {
    let world = &game.mission.world;
    if v.speed != 0 {
        return None;
    }
    let vehicle = VehicleMenu::nearby(world)
        .iter()
        .position(|found| found.id == v.id)?;
    let offset = v.parts.get(index)?.offset;
    let same = |i: usize| v.parts.get(i).is_some_and(|p| p.offset == offset);
    let (input, index) = match key {
        'm' => {
            let (device, part) = device_rows(&game.mission, v, true)
                .min_by_key(|(_, part)| !part.is_some_and(same))?;
            return Some(WorkScreen::Mend(device_id(v, device, part)));
        }
        'r' => {
            let data = world.map().catalog().vehicle_catalog().ok()?;
            let (part, damaged) = v
                .parts
                .iter()
                .enumerate()
                .filter(|(_, p)| {
                    data.parts()
                        .get(&p.part)
                        .is_some_and(|def| p.hp < def.durability)
                })
                .min_by_key(|(_, p)| p.offset != offset)?;
            if damaged.offset != offset {
                return Some(WorkScreen::FindRepair);
            }
            (VehicleInput::Repair, part)
        }
        'i' => (VehicleInput::Install, index),
        'o' => (
            VehicleInput::Remove,
            v.parts.iter().rposition(|p| p.offset == offset)?,
        ),
        'f' | 's' => {
            let (i, _) = world
                .vehicle_tank_options(v.id)
                .into_iter()
                .enumerate()
                .filter(|(_, option)| option.drain == (key == 's'))
                .min_by_key(|(_, option)| !same(option.part))?;
            (VehicleInput::Tanks, i)
        }
        _ => return None,
    };
    let menu = VehicleMenu {
        vehicle,
        input,
        index,
        ..Default::default()
    };
    menu.valid(&game.mission, Mode::Vehicle)
        .then_some(WorkScreen::Console(menu))
}

impl Session<'_> {
    pub(in crate::controls) fn inspect_vehicle(&mut self) -> Result<()> {
        let (v, at) = self
            .panel
            .inspecting(self)
            .context("vehicle out of reach")?;
        let row = v
            .parts
            .iter()
            .find(|p| v.position(p.offset) == Some(at))
            .map(|p| row_id(v.id, p.offset))
            .context("missing vehicle part")?;
        let anchor = self.panel.pages[0];
        self.open_panel_with_return(INSPECTION.id, None)?;
        self.panel.pages.push(anchor);
        self.panel.row = Some(row);
        Ok(())
    }

    pub(in crate::controls) fn vehicle_inspection_choice(
        &mut self,
        row: u64,
        action: char,
    ) -> Result<()> {
        ensure!(
            self.panel.edge_vehicle_page().is_none(),
            "cross the boundary before working on this vehicle"
        );
        if matches!(action, 'e' | 'a') {
            return self.choose(INSPECTION.id, row, Deed::Act(action));
        }
        let (v, _) = self.panel.inspecting(self).context("no vehicle in reach")?;
        let (id, index) = mount(self, row).context("missing vehicle mount")?;
        ensure!(id == v.id, "different vehicle");
        match work_at(self, v, index, action).context("no such work on this mount")? {
            WorkScreen::Console(menu) => {
                self.begin_vehicle()?;
                self.vehicle = menu;
            }
            WorkScreen::Mend(device) => {
                let anchor = self.panel.pages[0];
                self.open_panel(DEVICE_LIST.id)?;
                self.panel.pages.push(anchor);
                self.panel.vehicle_mending = true;
                self.panel.row = Some(device);
            }
            WorkScreen::FindRepair => {
                self.panel.row = Some(repair_target(self, v).context("no damaged part")?);
                self.panel.filter.clear();
            }
        }
        Ok(())
    }
}
