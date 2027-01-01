//! Inspect one vehicle in its own axes. The player selects a physical mount,
//! and work continues in the existing vehicle console or device list.
mod overview;
mod work;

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
    choose: apply_inspection,
};

/// Coordinates on the blueprint, in squares, with the front pointing up.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct VehiclePlan {
    name: String,
    summary: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    overview: Vec<overview::Group>,
    mounts: Vec<Mount>,
    /// Only where vehicles can have several decks.
    #[serde(skip_serializing_if = "Option::is_none")]
    deck: Option<DeckView>,
}

/// Which deck the plan shows, and the outline of the one below it.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct DeckView {
    name: String,
    below: String,
    outline: Vec<[i32; 2]>,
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
        if let Some(deck) = &mut self.deck {
            clean(&mut deck.name);
            clean(&mut deck.below);
        }
        self.summary.iter_mut().for_each(clean);
        for section in &mut self.overview {
            clean(&mut section.heading);
            section.lines.iter_mut().for_each(clean);
        }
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

/// This bit of a row stands for the empty deck above the highest one, where
/// a frame can start a new deck. Vehicle ids are far smaller.
const NEW_DECK: u64 = 1 << 63;

/// A mount on one deck of the examined vehicle.
struct Spot<'a> {
    deck: &'a Vehicle,
    /// The first part at the mount.
    index: usize,
    /// The place right above it, on a deck that does not exist yet.
    new_deck: bool,
}

impl Spot<'_> {
    fn row(&self) -> u64 {
        let row = row_id(self.deck.id, self.deck.parts[self.index].offset);
        if self.new_deck {
            row | NEW_DECK
        } else {
            row
        }
    }
    fn level(&self) -> u8 {
        self.deck.level() + u8::from(self.new_deck)
    }
}

/// The mount of a row on any deck of `v`.
fn spot<'a>(world: &'a World, v: &Vehicle, row: u64) -> Option<Spot<'a>> {
    let new_deck = row & NEW_DECK != 0;
    let deck = world
        .decks(v.id)
        .find(|deck| u64::from(deck.id) == (row & !NEW_DECK) >> 32)?;
    let index = deck
        .parts
        .iter()
        .position(|p| row_id(deck.id, p.offset) == row & !NEW_DECK)?;
    (!new_deck || top_deck(world, deck)).then_some(Spot {
        deck,
        index,
        new_deck,
    })
}

/// Whether another deck can begin above this one.
fn top_deck(world: &World, v: &Vehicle) -> bool {
    world.decks(v.id).last().is_some_and(|top| top.id == v.id) && world.can_raise_deck(v.id)
}

/// The nearest mount of the deck above or below.
fn beside_deck<'a>(world: &'a World, from: &Spot<'a>, up: bool) -> Option<Spot<'a>> {
    let to = |deck: &'a Vehicle, new_deck| {
        let [x, y] = from.deck.parts[from.index].offset;
        let far = |[a, b]: [i16; 2]| (a.abs_diff(x).max(b.abs_diff(y)), a, b);
        let nearest = (0..deck.parts.len()).min_by_key(|&i| (far(deck.parts[i].offset), i))?;
        Some(Spot {
            deck,
            index: nearest,
            new_deck,
        })
    };
    let level = from.level();
    let at = |level: Option<u8>| world.decks(from.deck.id).find(|d| Some(d.level()) == level);
    if !up {
        return to(at(level.checked_sub(1))?, false);
    }
    if from.new_deck {
        return None;
    }
    match at(level.checked_add(1)) {
        Some(deck) => to(deck, false),
        None if top_deck(world, from.deck) => to(from.deck, true),
        None => None,
    }
}

fn mount(game: &Session, row: u64) -> Option<(u32, usize)> {
    let world = &game.mission.world;
    let v = world.vehicle(((row & !NEW_DECK) >> 32) as u32)?;
    let found = spot(world, v, row)?;
    // Any deck of the vehicle within reach will do.
    world
        .decks(v.id)
        .flat_map(|deck| deck.parts.iter().map(move |p| (deck, p.offset)))
        .find_map(|(deck, offset)| game.vehicle_examine_target(deck.id, deck.position(offset)?))?;
    Some((found.deck.id, found.index))
}

impl PanelMenu {
    fn inspecting<'a>(&self, game: &'a Session) -> Option<(&'a Vehicle, Point)> {
        if self.edge_vehicle_page().is_some() {
            return self.edge_inspection_target(game);
        }
        let anchor = self.pages.first()?;
        let crate::controls::look::Key::Vehicle(id, at) =
            crate::controls::look::Key::read(anchor.key)?
        else {
            return None;
        };
        (anchor.row == 0).then_some((game.vehicle_examine_target(id, at)?, at))
    }

    pub(in crate::controls) fn valid_inspection(&self, game: &Session) -> bool {
        if self.id != INSPECTION.id {
            return true;
        }
        if self.pages.len() > 1 {
            return work::valid(game, self);
        }
        let Some((v, _)) = self.inspecting(game) else {
            return false;
        };
        self.cursor.is_none()
            && self.row.map_or(true, |row| {
                spot(&game.mission.world, v, row)
                    .is_some_and(|at| self.edge_vehicle_page().is_none() || at.deck.id == v.id)
            })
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

/// Both BN menus remember a physical vehicle, even when it has no controls.
/// Record the id alone, as the action needs neither a mount nor a device.
pub(super) fn tracking_label(world: &World, id: u32, lang: Language) -> Option<&'static str> {
    Some(if world.vehicle_tracking(id)? {
        lang.text("차량 위치 잊기", "Forget vehicle position")
    } else {
        lang.text("차량 위치 기억하기", "Remember vehicle position")
    })
}

impl Session<'_> {
    pub(super) fn track_vehicle(&mut self, id: u32) -> Result<()> {
        self.begin(INSPECTION.id, u64::from(id), Deed::Act('t'))?;
        self.cancel();
        Ok(())
    }
}

fn apply_inspection(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    ensure!(
        game.panel.edge_vehicle_page().is_none(),
        "cross the boundary before editing this vehicle"
    );
    if *deed == Deed::Act('t') {
        // Unlike using a device, observing someone else's vehicle is not theft.
        let on = game
            .mission
            .world
            .toggle_vehicle_tracking(u32::try_from(row)?)?;
        game.tell(if on {
            Message::new(
                Tone::Good,
                "이 차량의 위치를 추적합니다.",
                "You start keeping track of this vehicle's position.",
            )
        } else {
            Message::new(
                Tone::Plain,
                "차량 위치 추적을 중단합니다.",
                "You stop keeping track of the vehicle position.",
            )
        });
        return Ok(Step::Changed);
    }
    let (id, index) = mount(game, row)
        .filter(|_| row & NEW_DECK == 0)
        .context("no such vehicle mount in reach")?;
    let world = &mut game.mission.world;
    if let Deed::Text { field, text } = deed {
        let v = world.vehicle(id).context("missing vehicle")?;
        let offset = v.parts[index].offset;
        let changed = match field.as_str() {
            "vehicle-crew" => {
                let ally = (!text.is_empty()).then(|| text.parse()).transpose()?;
                world.assign_vehicle_crew(id, offset, ally)?
            }
            "vehicle-shape" => world.change_vehicle_shape(id, offset, text)?,
            "vehicle-fuel" => world.unload_vehicle_fuel(id, text)? > 0,
            _ => return change_text(world, id, index, deed),
        };
        return Ok(if changed { Step::Changed } else { Step::Free });
    }
    change_text(world, id, index, deed)
}

fn change_text(world: &mut World, id: u32, index: usize, deed: &Deed) -> Result<Step> {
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
        lines.push(format!(
            "{} {} km/h/s",
            tr("비행 가속도:", "Air Acceleration:"),
            kmh(craft.acceleration)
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
    if menu.pages.len() > 1 {
        return work::list(game, menu, lang);
    }
    let world = &game.mission.world;
    let tr = |ko, en| lang.text(ko, en);
    let mut list = ListPanel::new(INSPECTION.id, tr("차량 조사", "Examine vehicle"));
    let Some((v, _)) = menu.inspecting(game) else {
        return list;
    };
    let Ok(data) = world.map().catalog().vehicle_catalog() else {
        return list;
    };
    let remote = menu.edge_vehicle_page().is_some();
    let decked = world.vehicle_decks_enabled() && !remote;
    let shown = menu.row.and_then(|row| spot(world, v, row));
    let (v, new_deck) = shown
        .as_ref()
        .map_or((v, false), |at| (at.deck, at.new_deck));
    let level = v.level() + u8::from(new_deck);
    let name = lang.vehicle_name(world, v);
    list.title = format!("{} · {name}", list.title);
    if level > 0 || v.has_decks() {
        list.title = format!("{} · {}", list.title, lang.deck_name(level));
    }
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
            symbol: world
                .vehicle_plan_glyph(v, p.offset)
                .filter(|ch| !unprintable(*ch) && !ch.is_whitespace())
                .unwrap_or('#'),
            condition: 100,
            row: row_id(v.id, p.offset) | if new_deck { NEW_DECK } else { 0 },
            parts: Vec::new(),
        });
        if new_deck {
            slot.symbol = '·';
            continue;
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
        if let Some(text) = lang.vehicle_part_description(world, &p.part) {
            notes.push(format!("{} {text}", tr("설명:", "Description:")));
        }
        slot.parts.push(Part {
            name: lang.vehicle_part_name(world, &p.part).to_owned(),
            hp: p.hp,
            max,
            detail: notes.join(" · "),
        });
    }
    let below = (level > 0)
        .then(|| world.decks(v.id).find(|deck| deck.level() + 1 == level))
        .flatten();
    let deck = decked.then(|| {
        let mut outline: Vec<_> = below
            .iter()
            .flat_map(|deck| &deck.parts)
            .map(|p| [i32::from(p.offset[1]), -i32::from(p.offset[0])])
            .filter(|&[x, y]| !mounts.contains_key(&(y, x)))
            .collect();
        outline.sort_unstable();
        outline.dedup();
        DeckView {
            name: lang.deck_name(level),
            below: match below {
                Some(deck) => format!(
                    "{} +{}: {}",
                    tr("아래", "Below"),
                    deck.level(),
                    tr("참고용", "reference only")
                ),
                None => tr("아래: 참고할 층 없음", "Below: no reference").to_owned(),
            },
            outline,
        }
    });
    let mounts: Vec<_> = mounts.into_values().collect();
    for at in &mounts {
        let names = at
            .parts
            .iter()
            .map(|part| part.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let names = if new_deck {
            tr("비어 있음", "Empty").to_owned()
        } else {
            names
        };
        let mut row = PanelRow::new(
            at.row,
            [
                format!("{} ({:+},{:+})", at.symbol, at.x, at.y),
                names.clone(),
                format!("{}%", at.condition),
            ],
        );
        row.detail = if menu.row == Some(at.row) && !new_deck {
            at.parts
                .iter()
                .map(|part| {
                    if part.detail.is_empty() {
                        part.name.clone()
                    } else {
                        format!("{} · {}", part.name, part.detail)
                    }
                })
                .collect::<Vec<_>>()
                .join(" · ")
        } else {
            names
        };
        list.rows.push(row);
    }
    let engine = world.lead_deck(v).engine_on;
    let mut summary = vec![format!(
        "{} {} · {}",
        tr("부품", "Parts"),
        if new_deck { 0 } else { v.parts.len() },
        tr(
            if engine { "시동 켬" } else { "시동 끔" },
            if engine { "Engine on" } else { "Engine off" },
        )
    )];
    let overview = world.vehicle_overview(v.id);
    let groups = overview
        .as_ref()
        .map_or_else(Vec::new, |ov| overview::groups(world, v, ov, lang));
    if let Some(total) = world.vehicle_capacity(v.id).filter(|&n| n > 0) {
        let extra = overview.as_ref().map_or(String::new(), |ov| {
            if ov.battery_count > 0 {
                format!(" ({})", ov.battery_count)
            } else {
                String::new()
            }
        });
        summary.push(format!(
            "{} {}/{total} kJ{extra}",
            tr("전력", "Battery"),
            world.vehicle_charge(v.id)
        ));
    }
    let mut speed_cargo = Vec::new();
    if let Some(ov) = &overview {
        overview::instruments(world, v, ov, lang, &mut summary);
        let mut seats_wheels = Vec::new();
        if ov.seats_total > 0 {
            seats_wheels.push(format!(
                "{} {}/{}",
                tr("좌석:", "Seats:"),
                ov.seats_working,
                ov.seats_total
            ));
        }
        if ov.wheels_total > 0 {
            seats_wheels.push(format!(
                "{} {}/{}",
                tr("바퀴:", "Wheels:"),
                ov.wheels_working,
                ov.wheels_total
            ));
        }
        if !seats_wheels.is_empty() {
            summary.push(seats_wheels.join(" · "));
        }
        let mut mass_drag = vec![format!("{} {:.1} kg", tr("질량:", "Mass:"), ov.mass_kg)];
        if let Some(drag) = world.vehicle_effective_drag(v.base()) {
            mass_drag.push(format!("{} {drag:.2}", tr("저항:", "Drag:")));
        }
        summary.push(mass_drag.join(" · "));
        if let Some(limit) = world.vehicle_speed_limit(v.base()) {
            speed_cargo.push(format!(
                "{} {limit} {}",
                tr("제한 속도:", "Speed limit:"),
                tr("칸/턴", "tiles/turn")
            ));
        }
    }
    if let Some((used, total)) = world.vehicle_storage(v.id).filter(|&(_, total)| total > 0) {
        speed_cargo.push(format!(
            "{} {:.2}/{:.2} L",
            tr("화물", "Cargo"),
            used as f64 / 1000.0,
            total as f64 / 1000.0
        ));
    }
    if !speed_cargo.is_empty() {
        summary.push(speed_cargo.join(" · "));
    }
    if let Some((part_id, hp, max_hp)) = overview.as_ref().and_then(|ov| ov.most_damaged.as_ref()) {
        let pct = u32::from(*hp) * 100 / u32::from(*max_hp);
        summary.push(format!(
            "{} {} ({pct}%)",
            tr("최대 손상:", "Most damaged:"),
            lang.vehicle_part_name(world, part_id)
        ));
    }
    summary.extend(flight_lines(world, v.id, lang));
    if decked {
        summary.push(format!(
            "{} {}%",
            tr("안정성:", "Stability:"),
            world.vehicle_stability(v.id).unwrap_or(100)
        ));
    }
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
            overview: groups,
            mounts,
            deck,
        });
    }
    if remote {
        return list;
    }
    if let Some(at) = shown {
        if world.can_label_vehicle(v.id) && !new_deck {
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
            if work_at(game, &at, key).is_some() {
                list.action(key, label);
            }
        }
        work::actions(world, &at, &mut list, lang);
        if decked {
            for (key, up, label) in [
                ('<', true, tr("위층", "Up")),
                ('>', false, tr("아래층", "Down")),
            ] {
                if beside_deck(world, &at, up).is_some() {
                    list.action(key, label);
                }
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

fn work_at(game: &Session, at: &Spot<'_>, key: char) -> Option<WorkScreen> {
    let world = &game.mission.world;
    let (v, index) = (at.deck, at.index);
    if v.speed != 0 {
        return None;
    }
    let vehicle = VehicleMenu::listed(world)
        .iter()
        .position(|found| found.id == v.id)?;
    if at.new_deck {
        let menu = VehicleMenu {
            vehicle,
            input: VehicleInput::Extend,
            index,
            direction: Some('^'),
            ..Default::default()
        };
        return (key == 'i' && menu.valid(&game.mission, Mode::Vehicle))
            .then_some(WorkScreen::Console(menu));
    }
    if v.zone != world.active_zone() && !matches!(key, 'r' | 'i' | 'o') {
        return None;
    }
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
        if self.panel.pages.len() > 1 || matches!(action, 'w' | 'p' | 'd') {
            return work::choose(self, row, action);
        }
        if matches!(action, 'e' | 'a') {
            return self.choose(INSPECTION.id, row, Deed::Act(action));
        }
        let (v, _) = self.panel.inspecting(self).context("no vehicle in reach")?;
        mount(self, row).context("missing vehicle mount")?;
        let world = &self.mission.world;
        let at = spot(world, v, row).context("different vehicle")?;
        let v = at.deck;
        if matches!(action, '<' | '>') {
            let to = beside_deck(world, &at, action == '<').context("no deck there")?;
            self.panel.row = Some(to.row());
            self.panel.filter.clear();
            return Ok(());
        }
        match work_at(self, &at, action).context("no such work on this mount")? {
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
